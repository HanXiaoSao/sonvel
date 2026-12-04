mod rodio_output;

use std::io;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, select, tick};

pub use crate::base::bus::PlayerCommand;
use crate::base::bus::{self, AppEvent, EventSender, PlaybackSnapshot, PlaybackStatus};
use crate::domain::ports::AudioOutputPort;
use rodio_output::RodioAudioOutput;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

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
    position_offset: Duration,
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
            PlayerCommand::Play(path) => self.play(path),
            PlayerCommand::Pause => {
                if self.status == PlaybackStatus::Playing {
                    self.output.pause();
                    self.set_status(PlaybackStatus::Paused);
                }
            }
            PlayerCommand::Resume => {
                if self.status == PlaybackStatus::Paused && !self.output.is_finished() {
                    self.output.resume();
                    self.set_status(PlaybackStatus::Playing);
                }
            }
            PlayerCommand::Stop => {
                self.output.stop();
                self.current_path = None;
                self.position_offset = Duration::ZERO;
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
            PlayerCommand::Seek(position) => {
                self.seek(position, None);
            }
            PlayerCommand::SeekWithId {
                position,
                request_id,
            } => {
                self.seek(position, Some(request_id));
            }
        }
    }

    fn play(&mut self, path: PathBuf) {
        self.output.stop();
        self.current_path = None;
        self.position_offset = Duration::ZERO;
        if let Err(error) = self.output.play(&path) {
            tracing::error!(path = %path.display(), %error, "failed to play audio file");
            self.set_status(PlaybackStatus::Stopped);
            return;
        }
        self.current_path = Some(path);
        self.set_status(PlaybackStatus::Playing);
    }

    fn update_progress(&mut self) {
        if self.status == PlaybackStatus::Playing && self.output.is_finished() {
            self.set_status(PlaybackStatus::Stopped);
            bus::emit(&self.events, AppEvent::PlaybackEnded);
        }
        if self.status == PlaybackStatus::Playing {
            self.publish_progress();
        }
    }

    fn set_status(&mut self, status: PlaybackStatus) {
        if self.status != status {
            self.status = status;
            bus::emit(&self.events, AppEvent::PlaybackStatusChanged(status));
        }
        self.publish_progress();
    }

    fn publish_progress(&self) {
        bus::emit(
            &self.events,
            AppEvent::PlaybackProgress(PlaybackSnapshot {
                status: self.status,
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
        let was_paused = self.status == PlaybackStatus::Paused;
        match self.output.seek(&path, position) {
            Ok(()) => {
                if was_paused {
                    self.output.pause();
                }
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
                tracing::error!(path = %path.display(), %error, "failed to seek audio file");
                self.set_status(PlaybackStatus::Stopped);
                self.complete_seek(request_id, position, false);
            }
        }
    }

    fn complete_seek(&self, request_id: Option<u64>, position: Duration, succeeded: bool) {
        if let Some(request_id) = request_id {
            bus::emit(
                &self.events,
                AppEvent::PlaybackSeekCompleted {
                    request_id,
                    position,
                    succeeded,
                },
            );
        }
    }
}

impl PlayerHandle {
    pub fn command_sender(&self) -> Sender<PlayerCommand> {
        self.commands.clone()
    }

    pub fn send(&self, command: PlayerCommand) -> Result<(), PlayerError> {
        self.commands
            .send(command)
            .map_err(|_| PlayerError::CommandChannelClosed)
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
