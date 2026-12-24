//! Throughput of acknowledged firmware writes. Sampling follows the existing log tick.
use ltbox_device::edl::FlashProgress;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Meter {
    samples: VecDeque<(Instant, u64)>,
    total: u64,
    phase: usize,
    last_change: Option<Instant>,
}

impl Meter {
    pub(crate) fn sample(&mut self, now: Instant, phase: usize, progress: &FlashProgress) {
        let done = progress.operation_completed_bytes;
        let total = progress.operation_total_bytes;
        if phase != self.phase
            || total != self.total
            || self.samples.back().is_some_and(|&(_, bytes)| bytes > done)
        {
            *self = Self {
                phase,
                total,
                ..Default::default()
            };
        }
        if self.samples.back().is_none_or(|&(_, bytes)| bytes != done) {
            self.last_change = Some(now);
        }
        self.samples.push_back((now, done));
        while self
            .samples
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(5))
        {
            self.samples.pop_front();
        }
    }

    pub(crate) fn estimate(&self) -> Option<(u64, Duration)> {
        let &(start, initial) = self.samples.front()?;
        let &(now, done) = self.samples.back()?;
        let elapsed = now.duration_since(start).as_secs_f64();
        if elapsed < 1.0
            || now.duration_since(self.last_change?) >= Duration::from_secs(2)
            || done <= initial
            || done >= self.total
        {
            return None;
        }
        let bps = ((done - initial) as f64 / elapsed).round() as u64;
        (bps > 0).then(|| (bps, Duration::from_secs((self.total - done).div_ceil(bps))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_and_eta_require_a_stable_moving_transfer() {
        let mut meter = Meter::default();
        let t = Instant::now();
        let mut p = FlashProgress {
            operation_total_bytes: 1000,
            ..Default::default()
        };
        meter.sample(t, 6, &p);
        assert!(meter.estimate().is_none());
        p.operation_completed_bytes = 400;
        meter.sample(t + Duration::from_secs(2), 6, &p);
        assert_eq!(meter.estimate(), Some((200, Duration::from_secs(3))));
        meter.sample(t + Duration::from_secs(4), 6, &p);
        assert!(meter.estimate().is_none());
        p.operation_total_bytes = 2000;
        meter.sample(t + Duration::from_secs(5), 6, &p);
        assert!(meter.estimate().is_none());
        p.operation_completed_bytes = 800;
        meter.sample(t + Duration::from_secs(6), 7, &p);
        assert!(meter.estimate().is_none());
    }
}
