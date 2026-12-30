//! Turns samples into Markdown tables and CSV files.

use std::{
    fmt,
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
};

use halo2_proofs::{
    halo2curves::bn256::Fr,
    plonk::{AdviceCommitStrategy, ConstraintSystem},
};

use crate::{stats::Stats, Configuration, Sample};

const ADVICE_COMMITMENT: &str = "advice_commitment";

/// Results of a benchmark. Formats as Markdown.
pub struct Summary {
    name: String,
    k: u32,
    num_advice_columns: usize,
    num_lookups: usize,
    degree: usize,
    configurations: Vec<Configuration>,
}

impl Configuration {
    fn stats(&self, value: impl Fn(&Sample) -> f64) -> Stats {
        Stats::new(&self.samples.iter().map(value).collect::<Vec<_>>())
    }

    fn total(&self) -> Stats {
        self.stats(|sample| sample.total)
    }

    fn phase(&self, name: &str) -> Stats {
        self.stats(|sample| {
            sample
                .phases
                .iter()
                .find(|(phase, _)| *phase == name)
                .map_or(0.0, |(_, seconds)| *seconds)
        })
    }

    fn strategy_name(&self) -> &'static str {
        match self.strategy {
            AdviceCommitStrategy::ColumnByColumn => "column by column",
            AdviceCommitStrategy::Batched => "batched",
        }
    }
}

impl Summary {
    pub(crate) fn new(
        name: &str,
        k: u32,
        cs: &ConstraintSystem<Fr>,
        configurations: Vec<Configuration>,
    ) -> Self {
        Self {
            name: name.to_owned(),
            k,
            num_advice_columns: cs.num_advice_columns(),
            num_lookups: cs.lookups().len(),
            degree: cs.degree(),
            configurations,
        }
    }

    pub(crate) fn write_csv(&self, path: &Path) -> io::Result<()> {
        let mut file = BufWriter::new(File::create(path)?);
        writeln!(
            file,
            "k,advice_columns,threads,strategy,proof,phase,seconds"
        )?;
        for configuration in &self.configurations {
            for (proof, sample) in configuration.samples.iter().enumerate() {
                let total = ("total", sample.total);
                for (phase, seconds) in sample.phases.iter().chain([&total]) {
                    writeln!(
                        file,
                        "{},{},{},{},{proof},{phase},{seconds:.6}",
                        self.k,
                        self.num_advice_columns,
                        configuration.num_threads,
                        configuration.strategy_name(),
                    )?;
                }
            }
        }
        file.flush()
    }

    /// The configuration with the most threads that uses `strategy`.
    fn widest(&self, strategy: AdviceCommitStrategy) -> &Configuration {
        self.configurations
            .iter()
            .filter(|configuration| configuration.strategy == strategy)
            .max_by_key(|configuration| configuration.num_threads)
            .expect("every strategy is measured")
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "### {}\n\n2^{} rows, {} advice columns, {} lookups, degree {}, {} proofs per configuration\n",
            self.name,
            self.k,
            self.num_advice_columns,
            self.num_lookups,
            self.degree,
            self.configurations[0].samples.len(),
        )?;

        writeln!(
            f,
            "| Threads | Strategy | Advice commitment (ms) | Speed-up | Whole proof (ms) | Share of proof |\n\
             | ---: | --- | ---: | ---: | ---: | ---: |"
        )?;
        let baseline = self.configurations[0].phase(ADVICE_COMMITMENT).mean;
        for configuration in &self.configurations {
            let commitment = configuration.phase(ADVICE_COMMITMENT);
            let total = configuration.total();
            writeln!(
                f,
                "| {} | {} | {:.1} ± {:.1} | {:.2}x | {:.0} ± {:.0} | {:.1}% |",
                configuration.num_threads,
                configuration.strategy_name(),
                commitment.mean * 1e3,
                commitment.std_dev * 1e3,
                baseline / commitment.mean,
                total.mean * 1e3,
                total.std_dev * 1e3,
                100.0 * commitment.mean / total.mean,
            )?;
        }

        let before = self.widest(AdviceCommitStrategy::ColumnByColumn);
        let after = self.widest(AdviceCommitStrategy::Batched);
        let single = &self.configurations[0];
        writeln!(
            f,
            "\n| Phase | {} thread, {} (ms) | {} threads, {} (ms) | {} threads, {} (ms) | Share of last column |\n\
             | --- | ---: | ---: | ---: | ---: |",
            single.num_threads,
            single.strategy_name(),
            before.num_threads,
            before.strategy_name(),
            after.num_threads,
            after.strategy_name(),
        )?;
        for (phase, _) in &after.samples[0].phases {
            writeln!(
                f,
                "| {} | {:.1} | {:.1} | {:.1} | {:.1}% |",
                phase.replace('_', " "),
                single.phase(phase).mean * 1e3,
                before.phase(phase).mean * 1e3,
                after.phase(phase).mean * 1e3,
                100.0 * after.phase(phase).mean / after.total().mean,
            )?;
        }
        Ok(())
    }
}
