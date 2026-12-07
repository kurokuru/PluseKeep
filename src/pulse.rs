use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub const CHART_SECONDS: f32 = 60.0;
const STALE: Duration = Duration::from_secs(5);
const MAX_HISTORY: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Live,
    Estimated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub bpm: u16,
    pub source: Source,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub time: Instant,
    pub reading: Reading,
}

#[derive(Default)]
pub struct Pulse {
    measured: VecDeque<(Instant, u16)>,
    last_valid: Option<Instant>,
    lost_since: Option<Instant>,
    chart: VecDeque<Point>,
    pub reading: Option<Reading>,
}

impl Pulse {
    pub fn receive(&mut self, now: Instant, bpm: u16) {
        self.last_valid = Some(now);
        self.lost_since = None;
        // Keep one sample per second so fast notifiers do not skew the estimate.
        if let Some((time, last)) = self.measured.back_mut()
            && now.saturating_duration_since(*time) < Duration::from_secs(1)
        {
            *last = bpm;
        } else {
            self.measured.push_back((now, bpm));
            while self
                .measured
                .front()
                .is_some_and(|(time, _)| now.duration_since(*time) > MAX_HISTORY)
            {
                self.measured.pop_front();
            }
        }
    }

    pub fn lose_signal(&mut self, now: Instant) {
        if let Some(last_valid) = self.last_valid.take() {
            self.lost_since = Some(now.min(last_valid + STALE));
        }
    }

    pub fn tick(
        &mut self,
        now: Instant,
        simulate: bool,
        history_minutes: u64,
        timeout_minutes: u64,
    ) {
        if self
            .last_valid
            .is_some_and(|time| now.saturating_duration_since(time) >= STALE)
        {
            self.lose_signal(now);
        }
        self.reading = self.measured.back().and_then(|&(last_time, last)| {
            if self.last_valid.is_some() {
                return Some(Reading {
                    bpm: last,
                    source: Source::Live,
                });
            }
            let elapsed = now.saturating_duration_since(self.lost_since?);
            if simulate && (timeout_minutes == 0 || elapsed.as_secs() / 60 < timeout_minutes) {
                Some(Reading {
                    bpm: self.estimate(
                        last_time,
                        last,
                        elapsed.as_secs_f32().floor(),
                        history_minutes,
                    ),
                    source: Source::Estimated,
                })
            } else {
                None
            }
        });
        if let Some(reading) = self.reading
            && self.chart.back().is_none_or(|point| {
                point.reading.source != reading.source
                    || now.duration_since(point.time) >= Duration::from_secs(1)
            })
        {
            self.chart.push_back(Point { time: now, reading });
        }
        while self
            .chart
            .front()
            .is_some_and(|point| now.duration_since(point.time).as_secs_f32() > CHART_SECONDS + 1.0)
        {
            self.chart.pop_front();
        }
    }

    fn estimate(&self, anchor: Instant, last: u16, elapsed: f32, minutes: u64) -> u16 {
        let window = Duration::from_secs(minutes.clamp(1, 10) * 60);
        let mut count = 0.0;
        let mut sum = 0.0;
        let mut squared = 0.0;
        let mut low = last;
        let mut high = last;
        for &(_, bpm) in self
            .measured
            .iter()
            .rev()
            .take_while(|(time, _)| anchor.duration_since(*time) <= window)
        {
            let value = f32::from(bpm);
            count += 1.0;
            sum += value;
            squared += value * value;
            low = low.min(bpm);
            high = high.max(bpm);
        }
        let mean = sum / count;
        let variation = (squared / count - mean * mean).max(0.0).sqrt().min(12.0);
        let blend = 1.0 - (-elapsed / 32.0).exp();
        let wave = (elapsed * 0.18).sin() * 0.72 + (elapsed * 0.071).sin() * 0.28;
        (f32::from(last) + blend * (mean - f32::from(last) + variation * wave))
            .clamp(f32::from(low), f32::from(high))
            .round() as u16
    }

    pub fn average(&self, now: Instant) -> u16 {
        let Some(reading) = self.reading else {
            return 0;
        };
        let (sum, count) = self
            .chart
            .iter()
            .rev()
            .take_while(|point| now.duration_since(point.time) < Duration::from_secs(10))
            .fold((0_u32, 0_u32), |(sum, count), point| {
                (sum + u32::from(point.reading.bpm), count + 1)
            });
        (sum + count / 2)
            .checked_div(count)
            .map_or(reading.bpm, |average| average as u16)
    }

    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        self.chart.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_required_and_reconnect_takes_over_immediately() {
        let mut pulse = Pulse::default();
        let now = Instant::now();
        pulse.tick(now, true, 3, 0);
        assert_eq!(pulse.reading, None);
        pulse.receive(now, 83);
        pulse.tick(now, true, 3, 0);
        assert_eq!(pulse.reading.unwrap().source, Source::Live);

        let offline = now + STALE;
        pulse.tick(offline, true, 3, 0);
        assert_eq!(
            pulse.reading,
            Some(Reading {
                bpm: 83,
                source: Source::Estimated
            })
        );
        pulse.tick(offline + Duration::from_secs(60), true, 3, 1);
        assert_eq!(pulse.reading, None);
        pulse.tick(offline + Duration::from_secs(61), false, 3, 0);
        assert_eq!(pulse.reading, None);
        pulse.tick(offline + Duration::from_secs(62), true, 3, 0);
        assert_eq!(pulse.reading.unwrap().bpm, 83);

        let returned = offline + Duration::from_secs(65);
        pulse.receive(returned, 72);
        pulse.tick(returned, true, 3, 0);
        assert_eq!(
            pulse.reading,
            Some(Reading {
                bpm: 72,
                source: Source::Live
            })
        );
    }

    #[test]
    fn estimate_stays_within_the_recent_measured_range_and_varies() {
        let mut pulse = Pulse::default();
        let start = Instant::now();
        pulse.receive(start, 160);
        let later = start + Duration::from_secs(300);
        pulse.receive(later, 65);
        pulse.receive(later + Duration::from_secs(1), 85);
        pulse.lose_signal(later + Duration::from_secs(2));
        let mut seen = std::collections::HashSet::new();
        for second in 2..180 {
            pulse.tick(later + Duration::from_secs(second), true, 3, 0);
            let value = pulse.reading.unwrap().bpm;
            assert!((65..=85).contains(&value));
            seen.insert(value);
        }
        assert!(seen.len() > 3);
    }
}
