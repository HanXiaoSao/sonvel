//! rodio 音频输出实现。
//!
//! 只在 PlayerActor 专属线程内实例化：`OutputStream` / `Sink` 不跨线程，
//! 领域层只看到 [`AudioOutputPort`]。

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};

use crate::domain::ports::{AudioError, AudioOutputPort};

pub(crate) struct RodioAudioOutput {
    _stream: OutputStream,
    sink: Sink,
}

impl RodioAudioOutput {
    pub(crate) fn new() -> Result<Self, AudioError> {
        let stream = OutputStreamBuilder::open_default_stream()
            .map_err(|error| AudioError::Output(error.to_string()))?;
        let sink = Sink::connect_new(stream.mixer());
        Ok(Self {
            _stream: stream,
            sink,
        })
    }

    fn open_decoder(path: &Path) -> Result<Decoder<BufReader<File>>, AudioError> {
        let file = File::open(path).map_err(|error| AudioError::Decode(error.to_string()))?;
        Decoder::try_from(file).map_err(|error| AudioError::Decode(error.to_string()))
    }
}

impl AudioOutputPort for RodioAudioOutput {
    fn play(&mut self, path: &Path) -> Result<(), AudioError> {
        self.sink.clear();
        let decoder = Self::open_decoder(path)?;
        self.sink.append(decoder);
        self.sink.play();
        Ok(())
    }

    fn pause(&mut self) {
        self.sink.pause();
    }

    fn resume(&mut self) {
        self.sink.play();
    }

    fn stop(&mut self) {
        self.sink.clear();
    }

    fn seek(&mut self, path: &Path, position: Duration) -> Result<(), AudioError> {
        self.sink.clear();
        let decoder = Self::open_decoder(path)?.skip_duration(position);
        self.sink.append(decoder);
        self.sink.play();
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        self.sink.set_volume(volume);
    }

    fn get_position(&self) -> Duration {
        self.sink.get_pos()
    }

    fn is_finished(&self) -> bool {
        self.sink.empty()
    }

    fn recover(&mut self) -> Result<(), AudioError> {
        let volume = self.sink.volume();
        let stream = OutputStreamBuilder::open_default_stream()
            .map_err(|error| AudioError::Output(error.to_string()))?;
        let sink = Sink::connect_new(stream.mixer());
        sink.set_volume(volume);
        // 先替换 sink 再替换 stream：旧 sink 先释放，避免短暂持有已失效的 mixer。
        self.sink = sink;
        self._stream = stream;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use rodio::source::Source;

    /// `skip_duration` advances the decoder *before* Sink wraps the source in
    /// `track_position`. The wrapper's sample counter starts at zero: with a
    /// 100 Hz mono buffer, pulling 100 samples (one second) after seeking to
    /// 30 s reports one second, not 31 seconds. The actor must add the target
    /// offset exactly once. No sound card or real audio decoding is required.
    #[test]
    fn track_position_after_skip_starts_at_zero_and_counts_only_elapsed() {
        let mut source = rodio::buffer::SamplesBuffer::new(1, 100, vec![0.0_f32; 101 * 100])
            .skip_duration(Duration::from_secs(30))
            .track_position();

        assert_eq!(source.get_pos(), Duration::ZERO);
        let pulled = source.by_ref().take(100).count();
        assert_eq!(pulled, 100);
        assert_eq!(source.get_pos(), Duration::from_secs(1));
    }

    /// Same check through the actual Sink wrapper and its local source queue:
    /// no device, no decoder, just rodio's real `append` + `get_pos` pipeline.
    #[test]
    fn sink_after_append_skip_reports_elapsed_not_target_as_position() {
        let (sink, mut queue) = Sink::new();
        let samples = vec![0.25_f32; 105_000];
        let source = rodio::buffer::SamplesBuffer::new(1, 1_000, samples)
            .skip_duration(Duration::from_secs(30));
        sink.append(source);
        // Pull ten seconds of the remaining 75 seconds from the queue. Sink's
        // periodic access updates its position as samples are consumed.
        let mut pulled = 0usize;
        for _ in 0..10_500 {
            if queue.next().is_some() {
                pulled += 1;
            }
        }
        assert_eq!(pulled, 10_500);
        sink.pause();
        let reported = sink.get_pos();
        let nearest_second = reported.as_secs();
        assert_eq!(
            nearest_second, 10,
            "Sink must report elapsed 10s, not 30s + 10s, got {reported:?}"
        );
    }
}
