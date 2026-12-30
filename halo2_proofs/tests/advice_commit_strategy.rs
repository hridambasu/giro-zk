//! Checks that the scheduling of advice commitments never changes a proof.
//!
//! Proofs are compared at equal thread counts. halo2 seeds one RNG per thread to
//! sample the vanishing argument's blinding polynomial, so the thread count
//! itself influences the bytes of a proof, with or without batched commitments.

use ff::Field;
use halo2_proofs::{
    circuit::{Layouter, SimpleFloorPlanner, Value},
    halo2curves::{
        bn256::{Bn256, Fr},
        pasta::{EqAffine, Fp},
    },
    plonk::{
        create_proof, create_proof_with_strategy, keygen_pk, keygen_vk, verify_proof, Advice,
        AdviceCommitStrategy, Challenge, Circuit, Column, ConstraintSystem, Error, Expression,
        FirstPhase, SecondPhase, Selector,
    },
    poly::{
        commitment::ParamsProver,
        ipa::{
            commitment::{IPACommitmentScheme, ParamsIPA},
            multiopen::ProverIPA,
        },
        kzg::{
            commitment::{KZGCommitmentScheme, ParamsKZG},
            multiopen::{ProverSHPLONK, VerifierSHPLONK},
            strategy::SingleStrategy,
        },
        Rotation,
    },
    transcript::{
        Blake2bRead, Blake2bWrite, Challenge255, TranscriptReadBuffer, TranscriptWriterBuffer,
    },
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

const K: u32 = 6;
const WIDTH: usize = 7;
const ROWS: usize = 40;

/// The circuit has 8 blinded or unblinded columns in its first phase and one in
/// its second. These thread counts cover `columns % threads == 0`, a remainder,
/// and fewer columns than threads.
const THREAD_COUNTS: [usize; 6] = [1, 2, 3, 4, 8, 16];

/// BLAKE2b-128 digests of the proofs that an unmodified halo2_proofs v0.3.0
/// creates for the circuits and randomness below, for each of `THREAD_COUNTS`.
const UPSTREAM_KZG_DIGESTS: [&str; 6] = [
    "021fbc03184bcccd1469a4ddc55d94b1",
    "2a5acc1eee249428944c94a8aba741c0",
    "d83d291cc00a639ac87b917013650e08",
    "2cd73cc7691d6ad0e1f1e4d11ba9c3a3",
    "f07a7b138bd1beeab033d2802f30f9a7",
    "d5717a773c8dbe0f09d14d4d1e3e0933",
];
const UPSTREAM_IPA_DIGESTS: [&str; 6] = [
    "9119ea16d3abab8d5440efd91bedabf9",
    "4de07a7b3720a9f1a94955176ff9f550",
    "64778a92d564fba4e6d6e2f7c9171e5d",
    "22461efdef35889e5160412e1cf2eb2a",
    "6dd1f7c7f4882e9394985d257e5bc1ca",
    "fdfa066373f1108f38e92e6fe9ed0390",
];

/// `WIDTH` columns with `a[i + 1] = a[i]^2`, an unblinded copy of `a[0]`, and a
/// second-phase column that depends on a challenge. This covers every branch of
/// the code that blinds and commits advice columns.
#[derive(Clone)]
struct TestCircuit<F: Field> {
    seed: Value<F>,
}

#[derive(Clone)]
struct TestConfig {
    selector: Selector,
    powers: [Column<Advice>; WIDTH],
    unblinded: Column<Advice>,
    second_phase: Column<Advice>,
    challenge: Challenge,
}

impl<F: Field> Circuit<F> for TestCircuit<F> {
    type Config = TestConfig;
    type FloorPlanner = SimpleFloorPlanner;
    #[cfg(feature = "circuit-params")]
    type Params = ();

    fn without_witnesses(&self) -> Self {
        Self {
            seed: Value::unknown(),
        }
    }

    fn configure(meta: &mut ConstraintSystem<F>) -> TestConfig {
        let config = TestConfig {
            selector: meta.selector(),
            powers: [(); WIDTH].map(|_| meta.advice_column()),
            unblinded: meta.unblinded_advice_column(),
            second_phase: meta.advice_column_in(SecondPhase),
            challenge: meta.challenge_usable_after(FirstPhase),
        };
        meta.create_gate("powers", |meta| {
            let selector = meta.query_selector(config.selector);
            let powers = config
                .powers
                .map(|column| meta.query_advice(column, Rotation::cur()));
            let unblinded = meta.query_advice(config.unblinded, Rotation::cur());
            let second_phase = meta.query_advice(config.second_phase, Rotation::cur());
            let challenge = meta.query_challenge(config.challenge);

            let mut constraints: Vec<Expression<F>> = powers
                .windows(2)
                .map(|pair| pair[0].clone() * pair[0].clone() - pair[1].clone())
                .collect();
            constraints.push(powers[0].clone() - unblinded);
            constraints.push(powers[0].clone() * challenge - second_phase);
            constraints
                .into_iter()
                .map(move |constraint| selector.clone() * constraint)
                .collect::<Vec<_>>()
        });
        config
    }

    fn synthesize(&self, config: TestConfig, mut layouter: impl Layouter<F>) -> Result<(), Error> {
        let challenge = layouter.get_challenge(config.challenge);
        layouter.assign_region(
            || "powers",
            |mut region| {
                let mut start = self.seed;
                for row in 0..ROWS {
                    config.selector.enable(&mut region, row)?;
                    start = start + Value::known(F::ONE);
                    region.assign_advice(|| "", config.unblinded, row, || start)?;
                    region.assign_advice(|| "", config.second_phase, row, || start * challenge)?;
                    let mut power = start;
                    for column in config.powers {
                        region.assign_advice(|| "", column, row, || power)?;
                        power = power.map(|power| power.square());
                    }
                }
                Ok(())
            },
        )
    }
}

fn rng() -> ChaCha20Rng {
    ChaCha20Rng::seed_from_u64(0)
}

fn with_threads<T: Send>(num_threads: usize, f: impl FnOnce() -> T + Send) -> T {
    rayon::ThreadPoolBuilder::new()
        .num_threads(num_threads)
        .build()
        .unwrap()
        .install(f)
}

macro_rules! prove_all {
    ($scheme:ty, $prover:ty, $params:expr, $pk:expr, $circuits:expr) => {{
        let prove = |strategy| {
            let mut transcript = Blake2bWrite::<_, _, Challenge255<_>>::init(vec![]);
            create_proof_with_strategy::<$scheme, $prover, _, _, _, _>(
                $params,
                $pk,
                $circuits,
                &[&[], &[]],
                rng(),
                &mut transcript,
                strategy,
            )
            .unwrap();
            transcript.finalize()
        };
        THREAD_COUNTS.map(|num_threads| {
            let [reference, batched] = [
                AdviceCommitStrategy::ColumnByColumn,
                AdviceCommitStrategy::Batched,
            ]
            .map(|strategy| with_threads(num_threads, || prove(strategy)));
            assert!(
                reference == batched,
                "strategies disagree with {num_threads} threads"
            );
            batched
        })
    }};
}

fn digest(proof: &[u8]) -> String {
    blake2b_simd::Params::new()
        .hash_length(16)
        .hash(proof)
        .to_hex()
        .to_string()
}

#[test]
fn kzg_proofs_are_identical() {
    let params = ParamsKZG::<Bn256>::setup(K, rng());
    let circuits = [5, 11].map(|seed| TestCircuit {
        seed: Value::known(Fr::from(seed)),
    });
    let vk = keygen_vk(&params, &circuits[0]).unwrap();
    let pk = keygen_pk(&params, vk, &circuits[0]).unwrap();

    let proofs = prove_all!(
        KZGCommitmentScheme<Bn256>,
        ProverSHPLONK<'_, Bn256>,
        &params,
        &pk,
        &circuits
    );

    assert_eq!(
        proofs.each_ref().map(|proof| digest(proof)),
        UPSTREAM_KZG_DIGESTS
    );

    for (num_threads, proof) in THREAD_COUNTS.into_iter().zip(&proofs) {
        // `create_proof` keeps its upstream signature and output.
        let mut transcript = Blake2bWrite::<_, _, Challenge255<_>>::init(vec![]);
        with_threads(num_threads, || {
            create_proof::<KZGCommitmentScheme<Bn256>, ProverSHPLONK<'_, Bn256>, _, _, _, _>(
                &params,
                &pk,
                &circuits,
                &[&[], &[]],
                rng(),
                &mut transcript,
            )
        })
        .unwrap();
        assert!(&transcript.finalize() == proof);

        let mut transcript = Blake2bRead::<_, _, Challenge255<_>>::init(&proof[..]);
        verify_proof::<KZGCommitmentScheme<Bn256>, VerifierSHPLONK<'_, Bn256>, _, _, _>(
            &params,
            pk.get_vk(),
            SingleStrategy::new(&params),
            &[&[], &[]],
            &mut transcript,
        )
        .unwrap();
    }
}

#[test]
fn ipa_proofs_are_identical() {
    let params = ParamsIPA::<EqAffine>::new(K);
    let circuits = [5, 11].map(|seed| TestCircuit {
        seed: Value::known(Fp::from(seed)),
    });
    let vk = keygen_vk(&params, &circuits[0]).unwrap();
    let pk = keygen_pk(&params, vk, &circuits[0]).unwrap();

    let proofs = prove_all!(
        IPACommitmentScheme<EqAffine>,
        ProverIPA<'_, EqAffine>,
        &params,
        &pk,
        &circuits
    );
    assert_eq!(
        proofs.each_ref().map(|proof| digest(proof)),
        UPSTREAM_IPA_DIGESTS
    );
}
