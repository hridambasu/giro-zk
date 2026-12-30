//! Benchmarks the packed multi-Keccak circuit of zkevm-circuits.

use clap::Parser;
use halo2_proofs::{
    dev::{CellValue, MockProver},
    halo2curves::{bn256::Fr, ff::PrimeField},
};
use prover_bench::{run, Options};
use zkevm_circuits::{keccak_circuit::KeccakCircuit, util::SubCircuit};

/// Bytes absorbed by one application of the Keccak permutation.
const RATE: usize = 136;
/// Rows that one permutation occupies: 24 rounds plus one absorb step, with
/// zkevm-circuits' default of 12 rows each.
const ROWS_PER_PERMUTATION: usize = 25 * 12;

#[derive(Parser)]
#[command(about = "Benchmark the zkEVM Keccak circuit")]
struct Args {
    /// Base-2 logarithm of the number of rows.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(10..=24))]
    k: u32,

    /// Only check with the mock prover that the circuit is satisfied.
    #[arg(long)]
    check: bool,

    #[command(flatten)]
    options: Options,
}

/// Builds a circuit with `2^k` rows and as many full input blocks as fit.
fn circuit(k: u32) -> (KeccakCircuit<Fr>, usize) {
    let num_rows = (1 << k) - KeccakCircuit::<Fr>::unusable_rows();
    let num_permutations = num_rows / ROWS_PER_PERMUTATION - 2;
    // One byte short of a multiple of the rate, because padding needs a byte.
    let input = (0..num_permutations * RATE - 1).map(|i| i as u8).collect();
    (KeccakCircuit::new(num_rows, vec![input]), num_permutations)
}

/// Prints how many advice cells hold zero, a small value or a large value. Cells
/// in the blinding rows are left out.
fn print_cell_sizes(advice: &[Vec<CellValue<Fr>>]) {
    let (mut zero, mut small, mut large) = (0usize, 0usize, 0usize);
    for cell in advice.iter().flatten() {
        match cell {
            CellValue::Assigned(value) if *value != Fr::zero() => {
                // The representation is little-endian.
                if value.to_repr().as_ref()[8..].iter().all(|byte| *byte == 0) {
                    small += 1;
                } else {
                    large += 1;
                }
            }
            CellValue::Assigned(_) | CellValue::Unassigned => zero += 1,
            CellValue::Poison(_) => {}
        }
    }
    let percent = |count| 100.0 * count as f64 / (zero + small + large) as f64;
    println!(
        "Advice cells: {:.1}% zero, {:.1}% below 2^64, {:.1}% larger",
        percent(zero),
        percent(small),
        percent(large),
    );
}

fn main() {
    // zkevm-circuits reads its layout from this variable and would otherwise
    // default to the same value.
    std::env::set_var("KECCAK_ROWS", "12");

    let args = Args::parse();
    let (circuit, num_permutations) = circuit(args.k);
    println!(
        "Keccak circuit with 2^{} rows, hashing {} bytes in {num_permutations} permutation(s)",
        args.k,
        num_permutations * RATE - 1,
    );

    if args.check {
        let prover = MockProver::run(args.k, &circuit, vec![]).expect("circuit does not fit");
        prover.assert_satisfied();
        println!("Circuit is satisfied");
        print_cell_sizes(prover.advice());
        return;
    }
    println!(
        "{}",
        run("zkEVM Keccak circuit", args.k, &circuit, &args.options)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether `2^k` rows can hold a hash of a single input block.
    fn fits_one_block(k: u32) -> bool {
        // With zero rows requested, the circuit only assigns the rows it needs.
        let circuit = KeccakCircuit::<Fr>::new(0, vec![vec![1; RATE - 1]]);
        let prover = MockProver::run(k, &circuit, vec![]).expect("synthesis failed");
        prover.verify().is_ok()
    }

    #[test]
    fn needs_1024_rows() {
        assert!(!fits_one_block(9));
        assert!(fits_one_block(10));
    }
}
