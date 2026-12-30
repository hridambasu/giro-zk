# Raw measurements

One row per proof and phase, as written by the `--csv` option of the benchmarks.
The tables in the main README are the means and standard deviations of these rows.

| File | Command |
| --- | --- |
| `keccak-k10.csv` | `cargo run --release -- --k 10 --iterations 20` in `keccak-bench/` |
| `keccak-k12.csv` | `cargo run --release -- --k 12 --iterations 10` in `keccak-bench/` |
| `dense-k14-16cols.csv` | `cargo run --release -p prover-bench --bin dense -- --k 14 --columns 16 --iterations 20` |
| `dense-k14-3cols.csv` | `cargo run --release -p prover-bench --bin dense -- --k 14 --columns 3 --iterations 20` |

Machine: 2 ARM Cortex-A78 cores without simultaneous multithreading, 7 GB of memory,
Linux, Rust 1.100.1.
