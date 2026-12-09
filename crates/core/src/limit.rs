use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Token bucket shared by every connection. A rate of 0 means unlimited.
pub struct Limiter {
    state: Mutex<State>,
}

struct State {
    rate: u64,
    tokens: f64,
    last: Instant,
}

impl Limiter {
    pub fn new(rate: u64) -> Self {
        Self {
            state: Mutex::new(State {
                rate,
                tokens: 0.0,
                last: Instant::now(),
            }),
        }
    }

    pub fn set_rate(&self, rate: u64) {
        let mut s = self.state.lock().unwrap();
        s.rate = rate;
        s.tokens = s.tokens.min(rate as f64);
    }

    /// Takes `n` bytes from the bucket, sleeping off any deficit.
    pub async fn acquire(&self, n: usize) {
        let wait = {
            let mut s = self.state.lock().unwrap();
            if s.rate == 0 {
                return;
            }
            let now = Instant::now();
            let rate = s.rate as f64;
            s.tokens = (s.tokens + now.duration_since(s.last).as_secs_f64() * rate).min(rate);
            s.last = now;
            s.tokens -= n as f64;
            if s.tokens < 0.0 {
                Duration::from_secs_f64(-s.tokens / rate)
            } else {
                Duration::ZERO
            }
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}
