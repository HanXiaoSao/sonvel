#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::domain::ports::{AudioError, AudioOutputPort};

#[derive(Default)]
struct OutputControls {
    position: Duration,
    seek_base: Duration,
    finished: bool,
    seek_error: Option<AudioError>,
    play_error: Option<AudioError>,
    recoveries: usize,
    fail_all_plays: bool,
}

/// 可控且无需声卡的端口。一个线程运行 Actor，测试用命令和事件断言。
#[derive(Clone, Default)]
struct ControlledOutput {
    state: Arc<Mutex<OutputControls>>,
    plays: Arc<Mutex<Vec<PathBuf>>>,
    pauses: Arc<Mutex<usize>>,
    resumes: Arc<Mutex<usize>>,
    seeks: Arc<Mutex<Vec<(PathBuf, Duration)>>>,
}

impl ControlledOutput {
    fn finish(&self) {
        self.state.lock().unwrap().finished = true;
    }

    fn set_position(&self, position: Duration) {
        self.state.lock().unwrap().position = position;
    }

    fn fail_next_seek(&self) {
        self.state.lock().unwrap().seek_error =
            Some(AudioError::Decode("test seek failure".into()));
    }

    fn fail_until_stopped(&self) {
        self.state.lock().unwrap().fail_all_plays = true;
    }

    fn count<T: Default + Clone>(cell: &Arc<Mutex<T>>) -> T {
        cell.lock().unwrap().clone()
    }
}

impl AudioOutputPort for ControlledOutput {
    fn play(&mut self, path: &Path) -> Result<(), AudioError> {
        self.plays.lock().unwrap().push(path.to_path_buf());
        let mut state = self.state.lock().unwrap();
        if state.fail_all_plays {
            return Err(AudioError::Decode("test decode failure".into()));
        }
        if let Some(error) = state.play_error.take() {
            return Err(error);
        }
        state.position = Duration::ZERO;
        state.seek_base = Duration::ZERO;
        state.finished = false;
        Ok(())
    }

    fn pause(&mut self) {
        // A test can set finished before calling Pause: this is the real boundary case
        // where rodio's Sink becomes empty just before the next tick runs.
        *self.pauses.lock().unwrap() += 1;
    }

    fn resume(&mut self) {
        *self.resumes.lock().unwrap() += 1;
    }

    fn stop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.finished = false;
        state.position = Duration::ZERO;
    }

    fn seek(&mut self, path: &Path, position: Duration) -> Result<(), AudioError> {
        self.seeks
            .lock()
            .unwrap()
            .push((path.to_path_buf(), position));
        let mut state = self.state.lock().unwrap();
        if let Some(error) = state.seek_error.take() {
            return Err(error);
        }
        // Production backend wraps skip_duration in TrackPosition: get_pos counts
        // only elapsed samples after the target. The actor retains the base once.
        state.position = Duration::ZERO;
        state.seek_base = position;
        state.finished = false;
        Ok(())
    }

    fn set_volume(&mut self, _: f32) {}

    fn get_position(&self) -> Duration {
        self.state.lock().unwrap().position
    }

    fn is_finished(&self) -> bool {
        self.state.lock().unwrap().finished
    }

    fn recover(&mut self) -> Result<(), AudioError> {
        self.state.lock().unwrap().recoveries += 1;
        Ok(())
    }
}

struct Harness {
    actor: Option<JoinHandle<()>>,
    commands: Sender<PlayerCommand>,
    shutdown: Sender<()>,
    events: bus::EventReceiver,
    output: ControlledOutput,
}

impl Harness {
    fn new() -> Self {
        let (events, events_rx) = bus::channel();
        let (commands, command_receiver) = bounded(100);
        let (shutdown, shutdown_receiver) = bounded(1);
        let output = ControlledOutput::default();
        struct Port(ControlledOutput);
        let thread_output = output.clone();
        impl AudioOutputPort for Port {
            fn play(&mut self, path: &Path) -> Result<(), AudioError> {
                self.0.play(path)
            }
            fn pause(&mut self) {
                self.0.pause();
            }
            fn resume(&mut self) {
                self.0.resume();
            }
            fn stop(&mut self) {
                self.0.stop();
            }
            fn seek(&mut self, path: &Path, position: Duration) -> Result<(), AudioError> {
                self.0.seek(path, position)
            }
            fn set_volume(&mut self, volume: f32) {
                self.0.set_volume(volume);
            }
            fn get_position(&self) -> Duration {
                self.0.get_position()
            }
            fn is_finished(&self) -> bool {
                self.0.is_finished()
            }
            fn recover(&mut self) -> Result<(), AudioError> {
                self.0.recover()
            }
        }
        let actor = thread::Builder::new()
            .name("sonvel-player-tests".into())
            .spawn(move || {
                let actor = PlayerActor {
                    output: Box::new(Port(thread_output.clone())),
                    events,
                    status: PlaybackStatus::Stopped,
                    volume: 1.0,
                    current_path: None,
                    position_offset: Duration::ZERO,
                    session: PlaybackSessionId::default(),
                    ended: false,
                    revision: 0,
                };
                actor.run(command_receiver, shutdown_receiver);
            })
            .unwrap();
        Self {
            actor: Some(actor),
            commands,
            shutdown,
            events: events_rx,
            output,
        }
    }

    fn send(&self, command: PlayerCommand) {
        self.commands.send(command).unwrap();
    }

    fn drain_until(&self, predicate: impl Fn(&AppEvent) -> bool) -> Vec<AppEvent> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut drained = Vec::new();
        loop {
            drained.extend(self.events.drain(64));
            if let Some(pos) = drained.iter().position(&predicate) {
                return drained.drain(..=pos).collect();
            }
            assert!(Instant::now() < deadline, "timed out; got {drained:?}");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.shutdown.send(());
        if let Some(actor) = self.actor.take() {
            actor.join().unwrap();
        }
    }
}

fn session_id(raw: u64) -> PlaybackSessionId {
    PlaybackSessionId::from_raw(raw)
}

fn play(h: &Harness, id: u64, path: &str) {
    h.send(PlayerCommand::Play {
        session: session_id(id),
        path: PathBuf::from(path),
    });
}

fn playing(h: &Harness, id: u64) {
    let events = h.drain_until(|event| matches!(event, AppEvent::PlaybackStatusChanged { session, status, .. } if *session == session_id(id) && *status == PlaybackStatus::Playing));
    assert!(!events.is_empty());
}

#[test]
fn seek_reports_target_plus_elapsed_once() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    h.send(PlayerCommand::Seek {
        session: session_id(1),
        position: Duration::from_secs(30),
        request_id: Some(7),
    });
    let ack = h.drain_until(|event| {
        matches!(
            event,
            AppEvent::PlaybackSeekCompleted {
                request_id: 7,
                succeeded: true,
                ..
            }
        )
    });
    assert!(ack.iter().any(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.position == Duration::from_secs(30))));
    h.output.set_position(Duration::from_secs(3));
    let events = h.drain_until(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.session == session_id(1) && snapshot.position == Duration::from_secs(33)));
    assert!(events.iter().any(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.position == Duration::from_secs(33))));
}

#[test]
fn seek_advances_from_target_and_ends_at_target_plus_elapsed() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    h.send(PlayerCommand::Seek {
        session: session_id(1),
        position: Duration::from_secs(30),
        request_id: Some(1),
    });
    h.drain_until(|event| {
        matches!(
            event,
            AppEvent::PlaybackSeekCompleted {
                request_id: 1,
                succeeded: true,
                ..
            }
        )
    });
    assert_eq!(
        h.output.seeks.lock().unwrap().last().unwrap().1,
        Duration::from_secs(30)
    );
    // get_pos is elapsed after the skip_duration target, not the absolute position.
    h.output.set_position(Duration::from_secs(9));
    h.drain_until(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.position == Duration::from_secs(39)));
    let events = h.drain_until(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.position == Duration::from_secs(39)));
    assert!(!events.iter().any(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.position == Duration::from_secs(60))));
    h.output.set_position(Duration::from_secs(10));
    h.output.finish();
    h.drain_until(
        |event| matches!(event, AppEvent::PlaybackEnded { session } if *session == session_id(1)),
    );
    assert_eq!(ControlledOutput::count(&h.output.seeks).len(), 1);
}

#[test]
fn stale_manual_seek_gets_a_failure_ack_for_its_own_session_and_is_never_replayed() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    play(&h, 2, "b.mp3");
    playing(&h, 2);
    h.send(PlayerCommand::Seek {
        session: session_id(1),
        position: Duration::from_secs(42),
        request_id: Some(88),
    });
    let events = h.drain_until(|event| {
        matches!(
            event,
            AppEvent::PlaybackProgress(snapshot)
                if snapshot.session == session_id(2)
        )
    });
    let ack = h.events.drain(64).into_iter().chain(events);
    assert!(ack.into_iter().any(|event| matches!(
        event,
        AppEvent::PlaybackSeekCompleted {
            session,
            request_id: 88,
            position,
            succeeded: false,
            ..
        } if session == session_id(1) && position == Duration::from_secs(42)
    )));
    assert_eq!(ControlledOutput::count(&h.output.seeks).len(), 0);
}

#[test]
fn pause_before_finished_check_still_emits_exactly_one_ended() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    // Make the Sink empty before Pause, then process Pause before the next actor tick.
    h.output.finish();
    h.send(PlayerCommand::Pause {
        session: session_id(1),
    });
    let events = h.drain_until(
        |event| matches!(event, AppEvent::PlaybackEnded { session } if *session == session_id(1)),
    );
    assert!(events.iter().any(|event| matches!(event, AppEvent::PlaybackStatusChanged { session, status: PlaybackStatus::Stopped, .. } if *session == session_id(1))));
    assert_eq!(
        ControlledOutput::count(&h.output.pauses),
        0,
        "empty output should end, not be paused"
    );
    // A second end tick or a stale resume cannot produce another Ended or play state.
    // Test model fails the seek hook: there must not be a seek on the finished output.
    h.send(PlayerCommand::Resume {
        session: session_id(1),
    });
    h.send(PlayerCommand::Seek {
        session: session_id(1),
        position: Duration::from_secs(1),
        request_id: None,
    });
    thread::sleep(Duration::from_millis(220));
    let later = h.events.drain(64);
    assert!(
        !later
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
    );
    assert_eq!(ControlledOutput::count(&h.output.resumes), 0);
    assert_eq!(ControlledOutput::count(&h.output.seeks).len(), 0);
}

#[test]
fn resume_observing_an_exhausted_paused_sink_finishes_once() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    h.send(PlayerCommand::Pause {
        session: session_id(1),
    });
    h.drain_until(|event| {
        matches!(
            event,
            AppEvent::PlaybackStatusChanged {
                status: PlaybackStatus::Paused,
                ..
            }
        )
    });
    // The output may exhaust while the UI is paused. On explicit Resume it must
    // transition to the proper end, not return Paused and never auto-advance.
    h.output.finish();
    h.send(PlayerCommand::Resume {
        session: session_id(1),
    });
    h.drain_until(
        |event| matches!(event, AppEvent::PlaybackEnded { session } if *session == session_id(1)),
    );
    h.send(PlayerCommand::Resume {
        session: session_id(1),
    });
    thread::sleep(Duration::from_millis(220));
    assert_eq!(ControlledOutput::count(&h.output.resumes), 0);
    assert!(
        h.events
            .drain(64)
            .iter()
            .all(|event| !matches!(event, AppEvent::PlaybackEnded { .. }))
    );
}

#[test]
fn stale_commands_from_an_old_session_do_not_touch_the_new_track() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    h.send(PlayerCommand::Pause {
        session: session_id(1),
    });
    h.drain_until(|event| {
        matches!(
            event,
            AppEvent::PlaybackStatusChanged {
                status: PlaybackStatus::Paused,
                ..
            }
        )
    });
    // New play while old track is paused. Then old session's Resume / Seek / Pause arrive.
    play(&h, 2, "b.mp3");
    playing(&h, 2);
    h.send(PlayerCommand::Resume {
        session: session_id(1),
    });
    h.send(PlayerCommand::Seek {
        session: session_id(1),
        position: Duration::from_secs(20),
        request_id: Some(777),
    });
    h.send(PlayerCommand::Pause {
        session: session_id(1),
    });
    thread::sleep(Duration::from_millis(230));
    let events = h.events.drain(128);
    assert!(!events.iter().any(|event| matches!(event, AppEvent::PlaybackStatusChanged { session, .. } if *session == session_id(1))));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
    );
    // A stale manual seek receives a failure acknowledgement for the OLD
    // session so its own pending seek cannot hang. It is not executed and no
    // success is sent under the new session.
    assert!(events.iter().any(|event| matches!(
        event,
        AppEvent::PlaybackSeekCompleted { session, request_id: 777, succeeded: false, .. }
            if *session == session_id(1)
    )));
    assert!(!events.iter().any(|event| matches!(
        event,
        AppEvent::PlaybackSeekCompleted { session, succeeded: true, .. }
            if *session == session_id(2)
    )));
    assert!(events.iter().any(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.session == session_id(2) && snapshot.status == PlaybackStatus::Playing)));
    assert_eq!(ControlledOutput::count(&h.output.seeks).len(), 0);
    assert_eq!(ControlledOutput::count(&h.output.resumes), 0);
    assert_eq!(
        ControlledOutput::count(&h.output.pauses),
        1,
        "only the original track's Pause"
    );
    assert_eq!(
        ControlledOutput::count(&h.output.plays),
        vec![PathBuf::from("a.mp3"), PathBuf::from("b.mp3")]
    );
}

#[test]
fn failed_seek_ends_the_playback_once_and_a_retry_is_a_new_session() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    h.output.fail_next_seek();
    h.send(PlayerCommand::Seek {
        session: session_id(1),
        position: Duration::from_secs(10),
        request_id: Some(9),
    });
    // The acknowledgement is in the same critical channel behind Error and Failed.
    // Deliberately consume only those first two: an acknowledgement must not
    // disappear because a previous UI batch was full (no polling workaround).
    h.drain_until(|event| matches!(event, AppEvent::PlaybackFailed { session, .. } if *session == session_id(1)));
    h.events.drain(64); // consume the false acknowledgement for this deliberate failure
    // Since the error, no tick can emit Ended or Playing again for this session.
    thread::sleep(Duration::from_millis(220));
    let later = h.events.drain(64);
    assert!(
        !later
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
    );
    assert!(!later.iter().any(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.session == session_id(1) && snapshot.status != PlaybackStatus::Error)));
    play(&h, 2, "a.mp3");
    playing(&h, 2);
    h.output.finish();
    h.drain_until(
        |event| matches!(event, AppEvent::PlaybackEnded { session } if *session == session_id(2)),
    );
    h.send(PlayerCommand::Seek {
        session: session_id(2),
        position: Duration::from_secs(10),
        request_id: None,
    });
    h.send(PlayerCommand::Resume {
        session: session_id(2),
    });
    thread::sleep(Duration::from_millis(220));
    let later = h.events.drain(64);
    assert!(
        !later
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
    );
    assert!(
        !later
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackSeekCompleted { .. }))
    );
}

#[test]
fn loading_is_loading_then_real_playing_and_only_natural_finish_emits_ended_once() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    h.drain_until(|event| matches!(event, AppEvent::PlaybackStatusChanged { session, status: PlaybackStatus::Playing, .. } if *session == session_id(1)));
    assert_eq!(
        ControlledOutput::count(&h.output.plays),
        vec![PathBuf::from("a.mp3")]
    );
    h.output.set_position(Duration::from_secs(2));
    h.drain_until(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.position == Duration::from_secs(2)));
    h.output.finish();
    let ended = h.drain_until(
        |event| matches!(event, AppEvent::PlaybackEnded { session } if *session == session_id(1)),
    );
    assert_eq!(
        ended
            .iter()
            .filter(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
            .count(),
        1
    );
    thread::sleep(Duration::from_millis(220));
    assert!(
        !h.events
            .drain(64)
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
    );
    h.send(PlayerCommand::Pause {
        session: session_id(1),
    });
    thread::sleep(Duration::from_millis(220));
    assert!(
        !h.events
            .drain(64)
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
    );
    assert_eq!(ControlledOutput::count(&h.output.plays).len(), 1);
}

#[test]
fn pause_in_loading_cannot_pause_the_current_track_or_restart_decode() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    play(&h, 2, "b.mp3");
    playing(&h, 2);
    // A Pause from the old song sent while the new one is loading is ignored.
    h.send(PlayerCommand::Pause {
        session: session_id(1),
    });
    thread::sleep(Duration::from_millis(220));
    let later = h.events.drain(64);
    assert_eq!(
        ControlledOutput::count(&h.output.plays),
        vec![PathBuf::from("a.mp3"), PathBuf::from("b.mp3")],
        "stale pause never restarts decode"
    );
    assert_eq!(
        ControlledOutput::count(&h.output.pauses),
        0,
        "stale session cannot pause the new track"
    );
    assert!(later.iter().all(|event| !matches!(event, AppEvent::PlaybackStatusChanged { session, .. } if *session == session_id(1))));
    h.send(PlayerCommand::Pause {
        session: session_id(2),
    });
    h.drain_until(|event| matches!(event, AppEvent::PlaybackStatusChanged { session, status: PlaybackStatus::Paused, .. } if *session == session_id(2)));
    assert_eq!(ControlledOutput::count(&h.output.pauses), 1);
}

#[test]
fn pause_vs_end_does_not_lose_ended_or_emit_it_twice() {
    for index in 0..12 {
        let h = Harness::new();
        play(&h, 1, "a.mp3");
        playing(&h, 1);
        h.output.finish();
        h.send(PlayerCommand::Pause {
            session: session_id(1),
        });
        if index % 2 == 0 {
            thread::sleep(Duration::from_millis(210));
        }
        let batch = h.drain_until(|event| matches!(event, AppEvent::PlaybackEnded { session } if *session == session_id(1)));
        assert_eq!(
            batch
                .iter()
                .filter(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
                .count(),
            1,
            "iteration {index}"
        );
        thread::sleep(Duration::from_millis(20));
        assert!(
            !h.events
                .drain(64)
                .iter()
                .any(|event| matches!(event, AppEvent::PlaybackEnded { .. })),
            "iteration {index}"
        );
    }
}

#[test]
fn pause_and_resume_for_closed_old_session_never_hit_new_play() {
    let h = Harness::new();
    play(&h, 1, "a.mp3");
    playing(&h, 1);
    play(&h, 2, "b.mp3");
    playing(&h, 2);
    h.send(PlayerCommand::Pause {
        session: session_id(1),
    });
    h.send(PlayerCommand::Resume {
        session: session_id(1),
    });
    h.send(PlayerCommand::Seek {
        session: session_id(1),
        position: Duration::from_secs(7),
        request_id: None,
    });
    thread::sleep(Duration::from_millis(230));
    let events = h.events.drain(64);
    assert!(events.iter().all(|event| !matches!(event, AppEvent::PlaybackStatusChanged { session, .. } if *session == session_id(1))));
    assert_eq!(ControlledOutput::count(&h.output.pauses), 0);
    assert_eq!(ControlledOutput::count(&h.output.resumes), 0);
    assert_eq!(ControlledOutput::count(&h.output.seeks).len(), 0);
    assert!(events.iter().any(|event| matches!(event, AppEvent::PlaybackProgress(snapshot) if snapshot.session == session_id(2))));
}

#[test]
fn decode_failure_never_publishes_playing_or_ended_for_that_session() {
    let h = Harness::new();
    h.output.fail_until_stopped();
    play(&h, 7, "corrupt.mp3");
    let events = h.drain_until(|event| {
        matches!(event, AppEvent::PlaybackFailed { session, .. } if *session == session_id(7))
    });
    assert!(events.iter().any(|event| matches!(
        event,
        AppEvent::PlaybackStatusChanged { session, status: PlaybackStatus::Loading, .. }
            if *session == session_id(7)
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        AppEvent::PlaybackStatusChanged { session, status: PlaybackStatus::Error, .. }
            if *session == session_id(7)
    )));
    assert!(!events.iter().any(|event| matches!(
        event,
        AppEvent::PlaybackStatusChanged { session, status: PlaybackStatus::Playing, .. }
            if *session == session_id(7)
    )));
    assert!(!events.iter().any(|event| matches!(
        event,
        AppEvent::PlaybackProgress(PlaybackSnapshot { session, status: PlaybackStatus::Playing, .. })
            if *session == session_id(7)
    )));
    assert_eq!(
        ControlledOutput::count(&h.output.plays).len(),
        2,
        "initial attempt and one recovery retry"
    );
    assert_eq!(h.output.state.lock().unwrap().recoveries, 1);
    thread::sleep(Duration::from_millis(220));
    let later = h.events.drain(64);
    assert!(
        !later
            .iter()
            .any(|event| matches!(event, AppEvent::PlaybackEnded { .. }))
    );
    assert!(!later.iter().any(|event| matches!(
        event,
        AppEvent::PlaybackStatusChanged { session, status: PlaybackStatus::Playing, .. }
            if *session == session_id(7)
    )));
}
