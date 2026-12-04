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
