use std::sync::Mutex;
use std::time::Duration;

use tokio::time::{Instant, sleep};

/// Token bucket. Callers take what they already received and then wait off the
/// debt, so TCP back-pressure does the actual throttling.
pub(crate) struct Limiter {
    bucket: Mutex<Bucket>,
}

struct Bucket {
    /// Bytes per second; `0` means unlimited.
    rate: u64,
    tokens: f64,
    refilled: Instant,
}

const BURST_SECONDS: f64 = 0.1;
/// Upper bound per nap, so that a changed limit is noticed quickly.
const MAX_NAP: Duration = Duration::from_millis(100);

impl Limiter {
    pub fn new(rate: u64) -> Self {
        Self { bucket: Mutex::new(Bucket { rate, tokens: 0.0, refilled: Instant::now() }) }
    }

    pub fn rate(&self) -> u64 {
        self.bucket.lock().unwrap().rate
    }

    pub fn set_rate(&self, rate: u64) {
        let mut bucket = self.bucket.lock().unwrap();
        if bucket.rate != rate {
            *bucket = Bucket { rate, tokens: 0.0, refilled: Instant::now() };
        }
    }

    pub async fn take(&self, bytes: usize) {
        {
            let mut bucket = self.bucket.lock().unwrap();
            bucket.refill();
            if bucket.rate == 0 {
                return;
            }
            bucket.tokens -= bytes as f64;
        }
        loop {
            let nap = {
                let mut bucket = self.bucket.lock().unwrap();
                bucket.refill();
                if bucket.rate == 0 || bucket.tokens >= 0.0 {
                    return;
                }
                Duration::from_secs_f64((-bucket.tokens / bucket.rate as f64).min(1.0))
            };
            sleep(nap.clamp(Duration::from_millis(1), MAX_NAP)).await;
        }
    }
}

impl Bucket {
    fn refill(&mut self) {
        let now = Instant::now();
        let rate = self.rate as f64;
        let gained = now.duration_since(self.refilled).as_secs_f64() * rate;
        self.tokens = (self.tokens + gained).min(rate * BURST_SECONDS);
        self.refilled = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn holds_the_rate() {
        let limiter = Limiter::new(1_000_000);
        let start = Instant::now();
        for _ in 0..100 {
            limiter.take(50_000).await;
        }
        let seconds = start.elapsed().as_secs_f64();
        assert!((4.8..5.2).contains(&seconds), "{seconds}");
    }

    #[tokio::test(start_paused = true)]
    async fn lifting_the_limit_wakes_waiters() {
        let limiter = std::sync::Arc::new(Limiter::new(10));
        let waiter = tokio::spawn({
            let limiter = limiter.clone();
            async move { limiter.take(1_000_000).await }
        });
        sleep(Duration::from_secs(1)).await;
        limiter.set_rate(0);
        tokio::time::timeout(Duration::from_millis(200), waiter).await.unwrap().unwrap();
    }
}
