//! Measures how long each phase of halo2 proof generation takes, for different
//! thread counts and [`AdviceCommitStrategy`] values.
//!
//! [`run`] takes any circuit without public inputs over the BN254 scalar field.

#![deny(missing_docs)]

mod phases;
mod report;
mod stats;

use std::{path::PathBuf, time::Instant};

use halo2_proofs::{
    halo2curves::bn256::{Bn256, Fr},
    plonk::{
        create_proof_with_strategy, keygen_pk, keygen_vk, verify_proof, AdviceCommitStrategy,
        Circuit, ProvingKey,
    },
    poly::kzg::{
        commitment::{KZGCommitmentScheme, ParamsKZG},
        multiopen::{ProverSHPLONK, VerifierSHPLONK},
        strategy::SingleStrategy,
    },
    transcript::{
        Blake2bRead, Blake2bWrite, Challenge255, TranscriptReadBuffer, TranscriptWriterBuffer,
    },
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

use phases::PhaseTimer;
pub use report::Summary;

/// Command line options shared by all benchmarks.
#[derive(Clone, Debug, clap::Args)]
pub struct Options {
    /// Thread counts to measure. Defaults to the powers of two up to the number
    /// of available cores, and that number itself.
    #[arg(long, value_delimiter = ',')]
    pub threads: Vec<usize>,

    /// Number of measured proofs per configuration.
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(2..))]
    pub iterations: u32,

    /// Write one CSV row per configuration, phase and proof to this file.
    #[arg(long)]
    pub csv: Option<PathBuf>,
}

/// Durations of one proof, in seconds.
#[derive(Clone, Debug)]
struct Sample {
    total: f64,
    /// Phases in the order in which the prover enters them.
    phases: Vec<(&'static str, f64)>,
}

/// One combination of thread count and strategy.
struct Configuration {
    num_threads: usize,
    strategy: AdviceCommitStrategy,
    pool: rayon::ThreadPool,
    samples: Vec<Sample>,
}

fn default_thread_counts() -> Vec<usize> {
    let available = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut counts: Vec<usize> = std::iter::successors(Some(1), |n| Some(n * 2))
        .take_while(|n| *n < available)
        .collect();
    counts.push(available);
    counts
}

/// Proves `circuit` repeatedly under every configuration and summarises the
/// timings.
///
/// Configurations take turns, so slow drift in the machine's speed affects all
/// of them alike. The first round warms up caches and is discarded. Each proof
/// of that round is also verified.
pub fn run<C: Circuit<Fr> + Sync>(name: &str, k: u32, circuit: &C, options: &Options) -> Summary {
    let timer = PhaseTimer::install();

    let params = ParamsKZG::<Bn256>::setup(k, ChaCha20Rng::seed_from_u64(0));
    let vk = keygen_vk(&params, circuit).expect("keygen_vk failed");
    let pk = keygen_pk(&params, vk, circuit).expect("keygen_pk failed");

    let mut thread_counts = options.threads.clone();
    if thread_counts.is_empty() {
        thread_counts = default_thread_counts();
    }
    let mut configurations: Vec<Configuration> = thread_counts
        .into_iter()
        .flat_map(|num_threads| {
            [
                AdviceCommitStrategy::ColumnByColumn,
                AdviceCommitStrategy::Batched,
            ]
            .map(|strategy| Configuration {
                num_threads,
                strategy,
                pool: rayon::ThreadPoolBuilder::new()
                    .num_threads(num_threads)
                    .build()
                    .expect("cannot build thread pool"),
                samples: vec![],
            })
        })
        .collect();

    for round in 0..=options.iterations {
        eprintln!("round {round}/{}", options.iterations);
        for configuration in &mut configurations {
            let start = Instant::now();
            let proof = configuration
                .pool
                .install(|| prove(&params, &pk, circuit, configuration.strategy));
            let total = start.elapsed().as_secs_f64();
            let phases = timer.take();

            if round == 0 {
                verify(&params, &pk, &proof);
            } else {
                configuration.samples.push(Sample { total, phases });
            }
        }
    }

    let cs = pk.get_vk().cs();
    let summary = Summary::new(name, k, cs, configurations);
    if let Some(path) = &options.csv {
        summary.write_csv(path).expect("cannot write CSV file");
    }
    summary
}

fn prove<C: Circuit<Fr>>(
    params: &ParamsKZG<Bn256>,
    pk: &ProvingKey<halo2_proofs::halo2curves::bn256::G1Affine>,
    circuit: &C,
    strategy: AdviceCommitStrategy,
) -> Vec<u8> {
    let mut transcript = Blake2bWrite::<_, _, Challenge255<_>>::init(vec![]);
    create_proof_with_strategy::<KZGCommitmentScheme<Bn256>, ProverSHPLONK<'_, Bn256>, _, _, _, _>(
        params,
        pk,
        std::slice::from_ref(circuit),
        &[&[]],
        ChaCha20Rng::seed_from_u64(1),
        &mut transcript,
        strategy,
    )
    .expect("proof generation failed");
    transcript.finalize()
}

fn verify(
    params: &ParamsKZG<Bn256>,
    pk: &ProvingKey<halo2_proofs::halo2curves::bn256::G1Affine>,
    proof: &[u8],
) {
    let mut transcript = Blake2bRead::<_, _, Challenge255<_>>::init(proof);
    verify_proof::<KZGCommitmentScheme<Bn256>, VerifierSHPLONK<'_, Bn256>, _, _, _>(
        params,
        pk.get_vk(),
        SingleStrategy::new(params),
        &[&[]],
        &mut transcript,
    )
    .expect("proof verification failed");
}
