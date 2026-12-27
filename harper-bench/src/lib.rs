//! Wall-clock benchmarks for `harness = false` bench targets.
//!
//! Each benchmark warms up, then times batches of runs until enough samples are collected, and
//! prints the median, mean and spread of the time per run, with the throughput when a group
//! sets one. Names given on the command line (`cargo bench -- name`) select the benchmarks
//! whose full name contains one of them. A test run (`cargo test --benches`) runs each benchmark
//! once, and measures nothing.

use std::time::{Duration, Instant};

pub mod measurement {
    /// Time measured by the wall clock, the only measurement there is.
    pub struct WallTime;
}

/// What one run of a benchmark processes, to report a rate alongside the time.
#[derive(Debug, Clone, Copy)]
pub enum Throughput {
    Elements(u64),
    Bytes(u64),
}

/// Runs benchmarks and prints their results.
pub struct Criterion {
    filters: Vec<String>,
    /// Whether to measure, and not only to see that every benchmark runs.
    measure: bool,
    warm_up: Duration,
    measurement: Duration,
    samples: usize,
}

impl Default for Criterion {
    fn default() -> Self {
        Self::from_arguments(std::env::args().skip(1))
    }
}

impl Criterion {
    fn from_arguments(arguments: impl Iterator<Item = String>) -> Self {
        let (flags, filters): (Vec<_>, Vec<_>) = arguments.partition(|a| a.starts_with('-'));
        let has = |flag: &str| flags.iter().any(|f| f == flag);
        Self {
            filters,
            // Only `cargo bench` passes this flag.
            measure: has("--bench") && !has("--test"),
            warm_up: Duration::from_secs(1),
            measurement: Duration::from_secs(3),
            samples: 50,
        }
    }

    fn selected(&self, name: &str) -> bool {
        self.filters.is_empty() || self.filters.iter().any(|f| name.contains(f.as_str()))
    }

    pub fn bench_function<F: FnMut(&mut Bencher)>(&mut self, name: &str, f: F) -> &mut Self {
        if self.selected(name) {
            run(self, name, None, f);
        }
        self
    }

    pub fn benchmark_group(
        &mut self,
        name: impl Into<String>,
    ) -> BenchmarkGroup<'_, measurement::WallTime> {
        BenchmarkGroup {
            criterion: self,
            name: name.into(),
            throughput: None,
            _measurement: std::marker::PhantomData,
        }
    }
}

/// Benchmarks reported under one group name.
pub struct BenchmarkGroup<'a, M> {
    criterion: &'a mut Criterion,
    name: String,
    throughput: Option<Throughput>,
    _measurement: std::marker::PhantomData<M>,
}

impl<M> BenchmarkGroup<'_, M> {
    pub fn throughput(&mut self, throughput: Throughput) -> &mut Self {
        self.throughput = Some(throughput);
        self
    }

    pub fn bench_function<F: FnMut(&mut Bencher)>(&mut self, name: &str, f: F) -> &mut Self {
        let full = format!("{}/{name}", self.name);
        if self.criterion.selected(&full) {
            run(self.criterion, &full, self.throughput, f);
        }
        self
    }

    pub fn finish(self) {}
}

/// Times the routine a benchmark gives it.
pub struct Bencher {
    iterations: u64,
    elapsed: Duration,
}

impl Bencher {
    /// Runs `routine` the number of times this sample asks for.
    pub fn iter<O, R: FnMut() -> O>(&mut self, mut routine: R) {
        let start = Instant::now();
        for _ in 0..self.iterations {
            std::hint::black_box(routine());
        }
        self.elapsed = start.elapsed();
    }
}

fn sample<F: FnMut(&mut Bencher)>(f: &mut F, iterations: u64) -> Duration {
    let mut bencher = Bencher {
        iterations,
        elapsed: Duration::ZERO,
    };
    f(&mut bencher);
    bencher.elapsed
}

fn run<F: FnMut(&mut Bencher)>(
    criterion: &Criterion,
    name: &str,
    throughput: Option<Throughput>,
    mut f: F,
) {
    if !criterion.measure {
        sample(&mut f, 1);
        println!("{name:<56} runs");
        return;
    }

    // Warm up, doubling the batch, to learn roughly how long one run takes.
    let mut iterations = 1u64;
    let mut spent = Duration::ZERO;
    let mut runs = 0u64;
    while spent < criterion.warm_up {
        spent += sample(&mut f, iterations);
        runs += iterations;
        iterations = iterations.saturating_mul(2);
    }
    let per_run = spent.as_secs_f64() / runs as f64;
    let per_sample = criterion.measurement.as_secs_f64() / criterion.samples as f64;
    let batch = ((per_sample / per_run.max(1e-12)) as u64).max(1);

    let mut times: Vec<f64> = (0..criterion.samples)
        .map(|_| sample(&mut f, batch).as_secs_f64() / batch as f64)
        .collect();
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let (low, high) = (times[0], times[times.len() - 1]);

    let mut line = format!(
        "{name:<56} median {}  mean {}  [{} .. {}]",
        duration(median),
        duration(mean),
        duration(low),
        duration(high)
    );
    match throughput {
        Some(Throughput::Elements(n)) => {
            line.push_str(&format!("  {:.0} elements/s", n as f64 / median));
        }
        Some(Throughput::Bytes(n)) => {
            line.push_str(&format!("  {:.1} MiB/s", n as f64 / median / 1048576.0));
        }
        None => {}
    }
    println!("{line}");
}

fn duration(seconds: f64) -> String {
    if seconds >= 1.0 {
        format!("{seconds:.3} s")
    } else if seconds >= 1e-3 {
        format!("{:.3} ms", seconds * 1e3)
    } else if seconds >= 1e-6 {
        format!("{:.3} µs", seconds * 1e6)
    } else {
        format!("{:.1} ns", seconds * 1e9)
    }
}

#[cfg(test)]
mod tests {
    use super::Criterion;

    fn criterion(arguments: &[&str]) -> Criterion {
        Criterion::from_arguments(arguments.iter().map(|a| a.to_string()))
    }

    #[test]
    fn only_cargo_bench_measures() {
        assert!(criterion(&["--bench"]).measure);
        assert!(criterion(&["name", "--bench"]).measure);
        assert!(!criterion(&[]).measure);
        assert!(!criterion(&["name"]).measure);
        assert!(!criterion(&["--bench", "--test"]).measure);
    }

    #[test]
    fn a_test_run_runs_the_selected_benchmarks_once() {
        let mut runs = Vec::new();
        let mut criterion = criterion(&["--quiet", "group/a"]);
        let mut group = criterion.benchmark_group("group");
        for name in ["a", "b", "ab"] {
            group.bench_function(name, |bencher| bencher.iter(|| runs.push(name)));
        }
        group.finish();
        assert_eq!(runs, ["a", "ab"]);
    }
}

/// Defines a function named `$group` that runs the given benchmark functions.
#[macro_export]
macro_rules! criterion_group {
    ($group:ident, $($function:path),+ $(,)?) => {
        pub fn $group() {
            let mut criterion = $crate::Criterion::default();
            $($function(&mut criterion);)+
        }
    };
}

/// Defines `main` to run the given groups.
#[macro_export]
macro_rules! criterion_main {
    ($($group:path),+ $(,)?) => {
        fn main() {
            $($group();)+
        }
    };
}
