use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Token-bucket limiter shared by every connection.
pub struct Limiter {
    rate: AtomicU64,
    state: Mutex<(f64, Instant)>,
}

impl Limiter {
    pub fn new(rate: u64) -> Self {
        Limiter { rate: AtomicU64::new(rate), state: Mutex::new((0.0, Instant::now())) }
    }
    pub fn set(&self, rate: u64) {
        self.rate.store(rate, Ordering::Relaxed);
    }
    pub async fn take(&self, n: usize) {
        let rate = self.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return;
        }
        let wait = {
            let mut s = self.state.lock().unwrap();
            let now = Instant::now();
            let r = rate as f64;
            s.0 = (s.0 + now.duration_since(s.1).as_secs_f64() * r).min(r.max(16384.0));
            s.1 = now;
            s.0 -= n as f64;
            if s.0 < 0.0 { -s.0 / r } else { 0.0 }
        };
        if wait > 0.0 {
            tokio::time::sleep(Duration::from_secs_f64(wait.min(5.0))).await;
        }
    }
}
