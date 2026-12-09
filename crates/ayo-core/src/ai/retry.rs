use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self { max_attempts: 4, base_delay: Duration::from_millis(500), max_delay: Duration::from_secs(20) }
    }
}

impl RetryPolicy {
    /// Delay before retry number `attempt` (1-based): exponential, capped, with
    /// deterministic jitter derived from `attempt` (keeps tests reproducible).
    /// A server-provided Retry-After takes precedence (still capped).
    pub fn delay_for(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        if let Some(ra) = retry_after {
            return ra.min(self.max_delay);
        }
        let exp = self.base_delay.saturating_mul(1u32 << attempt.saturating_sub(1).min(16));
        let jitter_pct = 90 + (attempt * 37 % 21); // 90..=110
        (exp.saturating_mul(jitter_pct) / 100).min(self.max_delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_exponentially_and_caps() {
        let p = RetryPolicy { max_attempts: 10, base_delay: Duration::from_millis(100), max_delay: Duration::from_secs(1) };
        let d1 = p.delay_for(1, None);
        let d2 = p.delay_for(2, None);
        let d3 = p.delay_for(3, None);
        assert!(d2 > d1 && d3 > d2);
        assert_eq!(p.delay_for(12, None), Duration::from_secs(1));
    }

    #[test]
    fn retry_after_wins_but_is_capped() {
        let p = RetryPolicy { max_delay: Duration::from_secs(5), ..Default::default() };
        assert_eq!(p.delay_for(1, Some(Duration::from_secs(3))), Duration::from_secs(3));
        assert_eq!(p.delay_for(1, Some(Duration::from_secs(99))), Duration::from_secs(5));
    }

    #[test]
    fn jitter_is_within_ten_percent() {
        let p = RetryPolicy { base_delay: Duration::from_millis(1000), max_delay: Duration::from_secs(600), max_attempts: 9 };
        for a in 1..6u32 {
            let nominal = 1000u128 * (1u128 << (a - 1));
            let got = p.delay_for(a, None).as_millis();
            assert!(got >= nominal * 89 / 100 && got <= nominal * 111 / 100, "attempt {a}: {got} vs {nominal}");
        }
    }
}
