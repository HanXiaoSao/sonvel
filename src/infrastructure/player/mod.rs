#[cfg(test)]
mod playback_tests;
mod rodio_output;

use std::io;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, SendTimeoutError, Sender, bounded, select, tick};

pub use crate::base::bus::PlayerCommand;
use crate::base::bus::{
    self, AppEvent, EventSender, PlaybackSessionId, PlaybackSnapshot, PlaybackStatus,
};
use crate::domain::ports::{AudioError, AudioOutputPort};
use rodio_output::RodioAudioOutput;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
/// UI 线程发送播放命令的最长阻塞时间，避免 Actor 卡顿时冻结界面。
const COMMAND_SEND_TIMEOUT: Duration = Duration::from_millis(50);

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("failed to spawn player actor thread: {0}")]
    ThreadSpawn(#[source] io::Error),
    #[error("failed to initialize audio output: {0}")]
    AudioOutput(String),
    #[error("player actor exited during initialization")]
    InitializationChannelClosed,
    #[error("player command channel is closed")]
    CommandChannelClosed,
    #[error("player command channel timed out")]
    CommandTimeout,
    #[error("player actor thread panicked")]
    ThreadPanicked,
}

pub struct PlayerActor {
    /// 端口对象只在 Actor 线程内创建和持有，不要求 Send。
    output: Box<dyn AudioOutputPort>,
    events: EventSender,
    status: PlaybackStatus,
    volume: f32,
    current_path: Option<PathBuf>,
    /// `rodio_output` seeks by building a skip_duration source. `TrackPosition`
    /// wraps the post-skip source, so `Sink::get_pos` counts samples elapsed
    /// *after* the target; the target is recorded here exactly once.
    position_offset: Duration,
    session: PlaybackSessionId,
    ended: bool,
    /// Actor-local monotonic progress sequence, used to reject stale UI frames.
    revision: u64,
}

pub struct PlayerHandle {
    commands: Sender<PlayerCommand>,
    shutdown: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl PlayerActor {
    pub fn spawn(events: EventSender) -> Result<PlayerHandle, PlayerError> {
        let (commands, command_receiver) = bounded(100);
        let (shutdown, shutdown_receiver) = bounded(1);
        let (startup_sender, startup_receiver) = bounded(1);
        let worker = thread::Builder::new()
            .name("sonvel-player".to_owned())
            .spawn(move || {
                let output = match RodioAudioOutput::new() {
                    Ok(output) => Box::new(output) as Box<dyn AudioOutputPort>,
                    Err(error) => {
                        let _ = startup_sender.send(Err(error.to_string()));
                        return;
                    }
                };
                let actor = Self {
                    output,
                    events,
                    status: PlaybackStatus::Stopped,
                    volume: 1.0,
                    current_path: None,
                    position_offset: Duration::ZERO,
                    session: PlaybackSessionId::default(),
                    ended: false,
                    revision: 0,
                };
                if startup_sender.send(Ok(())).is_ok() {
                    actor.run(command_receiver, shutdown_receiver);
                }
            })
            .map_err(PlayerError::ThreadSpawn)?;

        match startup_receiver.recv() {
            Ok(Ok(())) => Ok(PlayerHandle {
                commands,
                shutdown,
                worker: Some(worker),
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(PlayerError::AudioOutput(error))
            }
            Err(_) => {
                let _ = worker.join();
                Err(PlayerError::InitializationChannelClosed)
            }
        }
    }

    fn run(mut self, commands: Receiver<PlayerCommand>, shutdown: Receiver<()>) {
        let progress_ticks = tick(PROGRESS_INTERVAL);
        loop {
            select! {
                recv(commands) -> command => match command {
                    Ok(command) => self.handle_command(command),
                    Err(_) => break,
                },
                recv(shutdown) -> _ => {
                    self.handle_command(PlayerCommand::Stop);
                    break;
                },
                recv(progress_ticks) -> _ => self.update_progress(),
            }
        }
    }

    fn handle_command(&mut self, command: PlayerCommand) {
        match command {
            PlayerCommand::Play { session, path } => self.play(session, path),
            PlayerCommand::Pause { session } if self.accepts(session) => {
                if self.status == PlaybackStatus::Playing {
                    if self.output.is_finished() {
                        self.finish_session();
                    } else {
                        self.output.pause();
                        self.set_status(PlaybackStatus::Paused);
                    }
                }
            }
            PlayerCommand::Resume { session } if self.accepts(session) => {
                if self.status == PlaybackStatus::Paused {
                    if self.output.is_finished() {
                        self.finish_session();
                    } else {
                        self.output.resume();
                        self.set_status(PlaybackStatus::Playing);
                    }
                }
            }
            PlayerCommand::Pause { .. } | PlayerCommand::Resume { .. } => {}
            PlayerCommand::Stop => {
                self.output.stop();
                self.current_path = None;
                self.position_offset = Duration::ZERO;
                self.ended = true;
                self.set_status(PlaybackStatus::Stopped);
            }
            PlayerCommand::SetVolume(volume) => {
                if volume.is_finite() && (0.0..=1.0).contains(&volume) {
                    self.volume = volume;
                    self.output.set_volume(volume);
                    self.publish_progress();
                } else {
                    tracing::warn!(volume, "ignoring invalid playback volume");
                }
            }
            PlayerCommand::Seek {
                session,
                position,
                request_id,
            } if self.accepts(session) => self.seek(position, request_id),
            PlayerCommand::Seek {
                session,
                position,
                request_id,
            } => {
                // The UI can queue a seek just before its Play, or after a newer
                // Play. Answer with a failure for the *requested* session so a
                // control seek waiting for an acknowledgement is never stranded.
                // This does not install that session or touch the current audio.
                self.complete_seek_for(session, request_id, position, false);
            }
        }
    }

    fn accepts(&self, session: PlaybackSessionId) -> bool {
        session.is_some() && self.session == session
    }

    fn play(&mut self, session: PlaybackSessionId, path: PathBuf) {
        // Even selecting the same file again is a new session. Older queued
        // Pause / Resume / Seek cannot target this playback.
        self.session = session;
        self.ended = false;
        self.output.stop();
        self.current_path = None;
        self.position_offset = Duration::ZERO;
        self.set_status(PlaybackStatus::Loading);

        match self.output.play(&path) {
            Ok(()) => self.mark_playing(path),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "playback failed, trying to recover audio output");
                // 默认设备切换/拔出后，旧 OutputStream 可能失效；重建一次再试。
                if let Err(recover_error) = self.output.recover() {
                    tracing::error!(%recover_error, "failed to recover audio output");
                    self.fail_playback(&path, &error);
                    return;
                }
                match self.output.play(&path) {
                    Ok(()) => self.mark_playing(path),
                    Err(retry_error) => {
                        tracing::error!(path = %path.display(), %retry_error, "playback still failed after recovering audio output");
                        self.fail_playback(&path, &retry_error);
                    }
                }
            }
        }
    }

    fn mark_playing(&mut self, path: PathBuf) {
        // 设备重建后 sink 音量会回到默认值，统一按 Actor 记录的音量设置。
        self.output.set_volume(self.volume);
        self.current_path = Some(path);
        self.ended = false;
        self.set_status(PlaybackStatus::Playing);
    }

    fn fail_playback(&mut self, path: &Path, error: &AudioError) {
        self.output.stop();
        self.current_path = None;
        self.position_offset = Duration::ZERO;
        self.ended = true;
        self.set_status(PlaybackStatus::Error);
        bus::emit(
            &self.events,
            AppEvent::PlaybackFailed {
                session: self.session,
                path: path.to_path_buf(),
                reason: playback_failure_reason(error),
            },
        );
    }

    fn update_progress(&mut self) {
        // A Pause can win the race with a tick when the Sink has just emptied.
        // Both states still have to produce the single natural-ended transition.
        if matches!(
            self.status,
            PlaybackStatus::Playing | PlaybackStatus::Paused
        ) && self.output.is_finished()
        {
            self.finish_session();
            return;
        }
        if self.status == PlaybackStatus::Playing {
            self.publish_progress();
        }
    }

    fn finish_session(&mut self) {
        // Every finished track emits exactly one Ended. Stop is not Ended.
        if self.ended {
            return;
        }
        self.ended = true;
        self.current_path = None;
        self.position_offset = Duration::ZERO;
        self.set_status(PlaybackStatus::Stopped);
        bus::emit(
            &self.events,
            AppEvent::PlaybackEnded {
                session: self.session,
            },
        );
    }

    fn set_status(&mut self, status: PlaybackStatus) {
        if self.status != status {
            self.status = status;
            self.revision = self.revision.wrapping_add(1).max(1);
            bus::emit(
                &self.events,
                AppEvent::PlaybackStatusChanged {
                    session: self.session,
                    revision: self.revision,
                    status,
                },
            );
        }
        self.publish_progress();
    }

    fn publish_progress(&mut self) {
        self.revision = self.revision.wrapping_add(1).max(1);
        bus::emit(
            &self.events,
            AppEvent::PlaybackProgress(PlaybackSnapshot {
                status: self.status,
                session: self.session,
                revision: self.revision,
                position: self
                    .position_offset
                    .saturating_add(self.output.get_position()),
                volume: self.volume,
            }),
        );
    }

    fn seek(&mut self, position: Duration, request_id: Option<u64>) {
        let Some(path) = self.current_path.clone() else {
            tracing::debug!(?position, "ignoring seek without an active track");
            self.complete_seek(request_id, position, false);
            return;
        };
        if self.ended {
            self.complete_seek(request_id, position, false);
            return;
        }
        let was_paused = self.status == PlaybackStatus::Paused;
        match self.output.seek(&path, position) {
            Ok(()) => {
                if was_paused {
                    self.output.pause();
                }
                // Record the target once. SkipDuration itself advances the decoder
                // without changing Sink's sample counter; the result is that the
                // displayed position is target + elapsed-after-seek, not 2 * target.
                self.position_offset = position;
                self.set_status(if was_paused {
                    PlaybackStatus::Paused
                } else {
                    PlaybackStatus::Playing
                });
                self.complete_seek(request_id, position, true);
            }
            Err(error) => {
                self.output.stop();
                self.current_path = None;
                self.position_offset = Duration::ZERO;
                self.ended = true;
                tracing::error!(path = %path.display(), %error, "failed to seek audio file");
                self.set_status(PlaybackStatus::Error);
                bus::emit(
                    &self.events,
                    AppEvent::PlaybackFailed {
                        session: self.session,
                        path: path.clone(),
                        reason: error.to_string(),
                    },
                );
                self.complete_seek(request_id, position, false);
            }
        }
    }

    fn complete_seek(&self, request_id: Option<u64>, position: Duration, succeeded: bool) {
        self.complete_seek_for(self.session, request_id, position, succeeded);
    }

    fn complete_seek_for(
        &self,
        session: PlaybackSessionId,
        request_id: Option<u64>,
        position: Duration,
        succeeded: bool,
    ) {
        if let Some(request_id) = request_id {
            bus::emit(
                &self.events,
                AppEvent::PlaybackSeekCompleted {
                    session,
                    revision: self.revision,
                    request_id,
                    position,
                    succeeded,
                },
            );
        }
    }
}

/// 把底层音频错误转成用户能理解的中文提示；详细信息仍写日志。
fn playback_failure_reason(error: &AudioError) -> String {
    match error {
        AudioError::Decode(message) if message.contains("os error 2") => {
            "文件不存在或已被移动，请重新扫描曲库".to_owned()
        }
        AudioError::Decode(_) => "音频文件无法解码，可能已损坏".to_owned(),
        AudioError::Output(_) => "音频输出设备不可用，请检查系统声音设置".to_owned(),
    }
}

impl PlayerHandle {
    pub fn command_sender(&self) -> Sender<PlayerCommand> {
        self.commands.clone()
    }

    /// 发送播放命令。
    ///
    /// 使用有限等待而不是无限阻塞：Actor 正在解码大文件或初始化设备时，
    /// UI 线程最多等待 50ms，超时后返回错误，避免界面冻结。
    pub fn send(&self, command: PlayerCommand) -> Result<(), PlayerError> {
        self.commands
            .send_timeout(command, COMMAND_SEND_TIMEOUT)
            .map_err(|error| match error {
                SendTimeoutError::Timeout(_) => PlayerError::CommandTimeout,
                SendTimeoutError::Disconnected(_) => PlayerError::CommandChannelClosed,
            })
    }

    pub fn shutdown(mut self) -> Result<(), PlayerError> {
        let _ = self.shutdown.send(());
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| PlayerError::ThreadPanicked)?;
        }
        Ok(())
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        let _ = self.shutdown.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::{PlayerActor, PlayerError};
    use crate::base::bus;

    #[test]
    #[ignore = "requires an available audio output device"]
    fn actor_starts_and_accepts_stop() -> Result<(), PlayerError> {
        let (events, _event_receiver) = bus::channel();
        PlayerActor::spawn(events)?.shutdown()
    }
}
