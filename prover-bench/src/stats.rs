//! Descriptive statistics.

/// Mean and sample standard deviation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stats {
    pub(crate) mean: f64,
    pub(crate) std_dev: f64,
}

impl Stats {
    /// Computes the statistics of at least two values.
    pub(crate) fn new(values: &[f64]) -> Self {
        assert!(values.len() > 1);
        let n = values.len() as f64;
        let mean = values.iter().sum::<f64>() / n;
        let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
        Self {
            mean,
            std_dev: variance.sqrt(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Stats;

    #[test]
    fn mean_and_sample_std_dev() {
        let stats = Stats::new(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
        assert_eq!(stats.mean, 5.0);
        assert!((stats.std_dev - (32.0f64 / 7.0).sqrt()).abs() < 1e-12);
    }
}
