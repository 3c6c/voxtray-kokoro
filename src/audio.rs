//! Audio output: one rodio sink, plus a level meter for the popup's bars.

use rodio::{buffer::SamplesBuffer, OutputStream, Sink, Source};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

pub const SAMPLE_RATE: u32 = 24_000;

pub struct Audio {
    pub sink: Arc<Sink>,
    /// RMS of the most recently played ~50 ms, as f32 bits.
    level: Arc<AtomicU32>,
}

impl Audio {
    pub fn new() -> Result<Self, String> {
        // OutputStream is !Send, so it lives on its own thread for the life of the daemon.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || match OutputStream::try_default() {
            Ok((stream, handle)) => {
                let _ = tx.send(Sink::try_new(&handle).map_err(|e| e.to_string()));
                let _keep = stream;
                loop {
                    std::thread::park();
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
            }
        });
        let sink = rx
            .recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("audio output: {e}"))?;
        Ok(Self {
            sink: Arc::new(sink),
            level: Arc::default(),
        })
    }

    pub fn play(&self, samples: Vec<f32>, rate: f32) {
        let src = Meter {
            inner: SamplesBuffer::new(1, SAMPLE_RATE, samples),
            level: self.level.clone(),
            sum: 0.0,
            n: 0,
        };
        self.sink.append(src.speed(rate));
    }

    /// Drop everything queued and leave the sink ready to play the next request.
    pub fn stop(&self) {
        self.sink.stop();
        self.sink.play();
        self.level.store(0, Ordering::Relaxed);
    }

    pub fn level(&self) -> f32 {
        if self.sink.empty() || self.sink.is_paused() {
            return 0.0;
        }
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

/// Passes samples through and publishes their RMS every 1200 samples (50 ms at 24 kHz).
struct Meter<S> {
    inner: S,
    level: Arc<AtomicU32>,
    sum: f32,
    n: u32,
}

impl<S: Iterator<Item = f32>> Iterator for Meter<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let s = self.inner.next()?;
        self.sum += s * s;
        self.n += 1;
        if self.n == 1200 {
            self.level
                .store((self.sum / 1200.0).sqrt().to_bits(), Ordering::Relaxed);
            (self.sum, self.n) = (0.0, 0);
        }
        Some(s)
    }
}

impl<S: Source<Item = f32>> Source for Meter<S> {
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}
