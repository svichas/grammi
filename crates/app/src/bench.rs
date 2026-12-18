//! `--bench-latency`: keypress to pixels (BRIEF §3). Types one character every 100 ms,
//! timing each from the write to the PTY to the start of the first frame drawn after
//! its echo reached the snapshot. That covers the shell's echo, the reader thread,
//! the snapshot copy and frame pacing, but not the OS input path or the display.

use std::time::{Duration, Instant};

const SAMPLES: usize = 50;

#[derive(Default)]
pub struct Latency {
    /// When the pending key went to the PTY, and the cursor column then.
    sent: Option<(Instant, Option<usize>)>,
    /// When its echo reached the snapshot.
    echoed: Option<Instant>,
    samples: Vec<Duration>,
}

impl Latency {
    /// Whether to type the next key now, with the cursor at column `col`; one at a time.
    pub fn probe(&mut self, col: Option<usize>) -> bool {
        if self.sent.is_some() || self.samples.len() >= SAMPLES {
            return false;
        }
        self.sent = Some((Instant::now(), col));
        true
    }

    /// Output reached the snapshot, with the cursor at column `col`. It is the echo once
    /// the cursor moved: an earlier wake-up may still be queued.
    pub fn output(&mut self, col: Option<usize>) {
        if let Some((_, before)) = self.sent
            && before != col
            && self.echoed.is_none()
        {
            self.echoed = Some(Instant::now());
        }
    }

    /// A key is out and its frame has not been drawn: keep frames coming.
    pub fn waiting(&self) -> bool {
        self.sent.is_some()
    }

    /// A frame started at `at`. Returns the report once every sample is in.
    pub fn frame(&mut self, at: Instant) -> Option<String> {
        let ((sent, _), echoed) = (self.sent?, self.echoed?);
        if at < echoed {
            return None;
        }
        self.samples.push(at - sent);
        (self.sent, self.echoed) = (None, None);
        (self.samples.len() >= SAMPLES).then(|| report(&mut self.samples))
    }
}

fn report(samples: &mut [Duration]) -> String {
    samples.sort();
    let ms = |q: f64| samples[((samples.len() - 1) as f64 * q) as usize].as_secs_f64() * 1000.0;
    format!(
        "keypress to frame over {} keys: min {:.1} ms, median {:.1} ms, p95 {:.1} ms, max {:.1} ms",
        samples.len(),
        ms(0.0),
        ms(0.5),
        ms(0.95),
        ms(1.0)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_run_from_the_key_to_the_first_frame_after_the_echo() {
        let mut latency = Latency::default();
        let t0 = Instant::now();
        assert!(latency.probe(Some(3)));
        assert!(!latency.probe(Some(3)), "one key at a time");
        latency.output(Some(3));
        assert_eq!(
            latency.frame(t0 + Duration::from_secs(1)),
            None,
            "no echo yet"
        );
        latency.output(Some(4));
        let echoed = latency.echoed.unwrap();
        assert_eq!(
            latency.frame(echoed - Duration::from_millis(1)),
            None,
            "frame began before the echo"
        );
        assert_eq!(latency.frame(echoed), None, "one sample of fifty");
        assert!(!latency.waiting());
        assert_eq!(latency.samples.len(), 1);
        for col in 4..SAMPLES + 3 {
            assert!(latency.probe(Some(col)));
            latency.output(Some(col + 1));
            let report = latency.frame(latency.echoed.unwrap());
            assert_eq!(report.is_some(), latency.samples.len() == SAMPLES);
        }
        assert!(!latency.probe(Some(0)), "done");
    }
}
