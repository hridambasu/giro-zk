//! Benchmarks a synthetic circuit whose advice cells are all full-size field
//! elements, the most expensive case for a multi-exponentiation.

use clap::Parser;
use halo2_proofs::{
    arithmetic::Field,
    circuit::{Layouter, SimpleFloorPlanner, Value},
    halo2curves::bn256::Fr,
    plonk::{Advice, Circuit, Column, ConstraintSystem, Error, Expression, Selector},
    poly::Rotation,
};
use prover_bench::{run, Options};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

#[derive(Parser)]
#[command(about = "Benchmark a circuit filled with full-size field elements")]
struct Args {
    /// Base-2 logarithm of the number of rows.
    #[arg(long, default_value_t = 14)]
    k: u32,

    /// Number of advice columns.
    #[arg(long, default_value_t = 16, value_parser = clap::value_parser!(u32).range(2..))]
    columns: u32,

    #[command(flatten)]
    options: Options,
}

/// A table in which every cell is the square of its left neighbour plus one.
#[derive(Clone)]
struct DenseCircuit {
    num_rows: usize,
    num_columns: usize,
}

impl Circuit<Fr> for DenseCircuit {
    type Config = (Selector, Vec<Column<Advice>>);
    type FloorPlanner = SimpleFloorPlanner;
    /// Number of advice columns.
    type Params = usize;

    fn without_witnesses(&self) -> Self {
        self.clone()
    }

    fn params(&self) -> usize {
        self.num_columns
    }

    fn configure_with_params(meta: &mut ConstraintSystem<Fr>, num_columns: usize) -> Self::Config {
        let selector = meta.selector();
        let columns: Vec<_> = (0..num_columns).map(|_| meta.advice_column()).collect();
        meta.create_gate("square plus one", |meta| {
            let selector = meta.query_selector(selector);
            let cells: Vec<_> = columns
                .iter()
                .map(|column| meta.query_advice(*column, Rotation::cur()))
                .collect();
            cells
                .windows(2)
                .map(|pair| {
                    let square = pair[0].clone() * pair[0].clone();
                    selector.clone() * (square + Expression::Constant(Fr::ONE) - pair[1].clone())
                })
                .collect::<Vec<_>>()
        });
        (selector, columns)
    }

    fn configure(_: &mut ConstraintSystem<Fr>) -> Self::Config {
        unreachable!("halo2 calls configure_with_params")
    }

    fn synthesize(
        &self,
        (selector, columns): Self::Config,
        mut layouter: impl Layouter<Fr>,
    ) -> Result<(), Error> {
        layouter.assign_region(
            || "table",
            |mut region| {
                let mut rng = ChaCha20Rng::seed_from_u64(2);
                for row in 0..self.num_rows {
                    selector.enable(&mut region, row)?;
                    let mut cell = Fr::random(&mut rng);
                    for column in &columns {
                        region.assign_advice(|| "cell", *column, row, || Value::known(cell))?;
                        cell = cell.square() + Fr::ONE;
                    }
                }
                Ok(())
            },
        )
    }
}

fn main() {
    let args = Args::parse();
    // Five blinding factors and one row for the permutation argument.
    let circuit = DenseCircuit {
        num_rows: (1 << args.k) - 6,
        num_columns: args.columns as usize,
    };
    println!("{}", run("Dense circuit", args.k, &circuit, &args.options));
}
