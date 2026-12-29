use std::time::Duration;

pub fn slot_at(elapsed: Duration, fps: u32) -> u64 {
    (elapsed.as_nanos() * fps as u128 / 1_000_000_000) as u64
}
pub fn time_of(slot: u64, fps: u32) -> Duration {
    Duration::from_nanos((slot as u128 * 1_000_000_000).div_ceil(fps as u128) as u64)
}

#[test]
fn skip_missed_slots_without_inserting_duplicate_frames() {
    assert_eq!(slot_at(Duration::from_millis(51), 60), 3);
    assert_eq!(time_of(3, 60), Duration::from_millis(50));
    for slot in 1..=36000 {
        let due = time_of(slot, 60);
        assert_eq!(slot_at(due, 60), slot);
        assert_eq!(slot_at(due - Duration::from_nanos(1), 60), slot - 1);
    }
    assert_eq!(time_of(36000, 60), Duration::from_secs(600));
}

pub struct Timing {
    elapsed: Duration,
    count: u64,
    // 100-microsecond buckets up to one second.
    histogram: Box<[u32]>,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            elapsed: Duration::ZERO,
            count: 0,
            histogram: vec![0; 10001].into_boxed_slice(),
        }
    }
}

impl Timing {
    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn add(&mut self, value: Duration) {
        self.elapsed += value;
        self.count += 1;
        self.histogram[value.as_nanos().div_ceil(100_000).min(10000) as usize] += 1;
    }

    pub fn summary(&self, name: &str) -> String {
        let mut cum = 0_u64;
        let p99 = self
            .histogram
            .iter()
            .position(|n| {
                cum += *n as u64;
                cum * 100 >= self.count * 99
            })
            .unwrap_or(10000);
        format!(
            "\"{name}_mean_ms\":{:.4},\"{name}_p99_ms\":{:.1}",
            self.elapsed.as_secs_f64() * 1e3 / self.count.max(1) as f64,
            p99 as f64 / 10.0
        )
    }
}
