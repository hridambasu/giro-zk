# halo2-batch-commit

A fork of [halo2](https://github.com/privacy-scaling-explorations/halo2) `v0.3.0` whose
prover commits to all advice columns in parallel, with benchmarks on the Keccak circuit of
[zkevm-circuits](https://github.com/privacy-scaling-explorations/zkevm-circuits).

On two cores, committing to the 205 advice columns of that circuit drops from 716 ms to
379 ms. The proofs stay the same, byte for byte.

## The problem

To commit to its witness, the halo2 prover computes one multi-scalar multiplication (MSM)
per advice column. Upstream computes them one after the other. Each MSM is already
multi-threaded: it cuts the column into one chunk per thread and adds up the partial sums.

That wastes work in two ways:

- **Every chunk repeats fixed costs.** halo2 uses Pippenger's bucket method. Each chunk pays
  for its own point doublings and bucket sums, however few points it holds. More threads
  mean smaller chunks and more repetition.
- **Every column is a barrier.** All threads wait for the slowest chunk before the next
  column starts.

## The change

`best_multiexp_batch` takes all columns at once and hands *whole columns* to threads. With
`t` threads and `m` columns:

1. The first `m - m % t` columns run as one task each.
2. The `r = m % t` columns left over are cut into `t / gcd(r, t)` chunks each, the coarsest
   cut that still divides evenly over the threads.
3. Whole columns start first. If one started last, the other threads would sit idle.

| Where | What |
| --- | --- |
| [`arithmetic.rs`](halo2_proofs/src/arithmetic.rs) | `best_multiexp_batch`, the scheduler described above |
| [`poly/commitment.rs`](halo2_proofs/src/poly/commitment.rs) | `Params::commit_lagrange_batch`, with parallel versions for KZG and IPA |
| [`plonk/prover.rs`](halo2_proofs/src/plonk/prover.rs) | `create_proof` uses the batch. `create_proof_with_strategy` can still select the upstream scheduling. `tracing` spans mark each prover phase |

The first commit of this repository is an unmodified copy of upstream, so
`git diff <first commit> -- halo2_proofs` shows exactly what changed.

`create_proof` keeps its signature. To use the fork in a project that depends on halo2
`v0.3.0` through Git, patch it in:

```toml
[patch."https://github.com/privacy-scaling-explorations/halo2.git"]
halo2_proofs = { path = "path/to/this/repository/halo2_proofs" }
```

### Proofs do not change

All randomness is drawn before the commitments are computed, and they enter the transcript
in the original order.
[A test](halo2_proofs/tests/advice_commit_strategy.rs) compares proofs with digests recorded
from an unmodified `v0.3.0`, for KZG and IPA and for 1 to 16 threads. Its circuit has two
phases and an unblinded column, and each proof covers two instances of it.

The comparison is per thread count, because upstream's proofs already depend on it: the
vanishing argument seeds one random number generator per thread.

### Cost

Each thread holds the scalars of its own column in canonical form. With `t` threads, that
takes up to `t - 1` more columns of memory than before, or 32 MB per thread at 2^20 rows.

## Benchmarks

All numbers are means and standard deviations over repeated proofs, using KZG (SHPLONK) over
BN254. Configurations take turns, and a warm-up round is discarded. *Column by column* is the
upstream scheduling and *batched* is this fork. Speed-ups are relative to one thread.

The machine has **two** ARM Cortex-A78 cores, so these results say nothing measured about
higher core counts. Raw data is in [`results/`](results).

### zkEVM Keccak circuit

This circuit has 205 advice columns, 123 lookups and degree 4 in its default layout. It needs
at least 2^10 rows. One Keccak permutation takes 312 rows, which would fit into 2^9, but
the absorb gate then reaches into the rows reserved for blinding.
[A test](keccak-bench/src/main.rs) checks both sizes.

| Rows | Threads | Strategy | Advice commitment (ms) | Speed-up | Whole proof (ms) | Share of proof |
| ---: | ---: | --- | ---: | ---: | ---: | ---: |
| 2^10 | 1 | column by column | 732.7 ± 3.0 | 1.00x | 7996 ± 11 | 9.2% |
| 2^10 | 2 | column by column | 716.2 ± 11.2 | 1.02x | 5333 ± 26 | 13.4% |
| 2^10 | 2 | **batched** | **378.7 ± 0.9** | **1.93x** | 4993 ± 24 | 7.6% |
| 2^12 | 1 | column by column | 1990.1 ± 0.9 | 1.00x | 28097 ± 24 | 7.1% |
| 2^12 | 2 | column by column | 1195.9 ± 18.7 | 1.66x | 16547 ± 64 | 7.2% |
| 2^12 | 2 | **batched** | **1022.5 ± 1.6** | **1.95x** | 16378 ± 46 | 6.2% |

Compared with upstream on the same two threads, the whole proof gets 6.4% faster at 2^10
rows and 1.0% faster at 2^12. Advice commitment is a small part of proving this circuit;
lookups and the quotient polynomial dominate.

### Dense circuit

This synthetic circuit fills every cell with a full-size field element. It has no lookups,
so commitments dominate. The case with three columns does not divide evenly over two threads.

| Rows | Columns | Threads | Strategy | Advice commitment (ms) | Speed-up | Whole proof (ms) | Share of proof |
| ---: | ---: | ---: | --- | ---: | ---: | ---: | ---: |
| 2^14 | 16 | 1 | column by column | 3272.1 ± 1.5 | 1.00x | 4712 ± 3 | 69.4% |
| 2^14 | 16 | 2 | column by column | 1783.0 ± 4.3 | 1.84x | 2596 ± 6 | 68.7% |
| 2^14 | 16 | 2 | **batched** | **1642.3 ± 3.9** | **1.99x** | 2457 ± 5 | 66.8% |
| 2^14 | 3 | 1 | column by column | 613.6 ± 0.3 | 1.00x | 1736 ± 1 | 35.3% |
| 2^14 | 3 | 2 | column by column | 330.9 ± 1.5 | 1.85x | 948 ± 2 | 34.9% |
| 2^14 | 3 | 2 | **batched** | **316.4 ± 0.9** | **1.94x** | 938 ± 3 | 33.7% |

With one thread, both strategies take the same time in every benchmark.

### Expected and measured speed-up

**Batched.** Whole columns are independent, so the expected speed-up is the number of
threads. The measured 1.93x to 1.99x on two threads is close to that.

**Compared with upstream.** For dense columns, the gain can be estimated by counting group
operations. An MSM over `n` points with window size `c = ⌈ln n⌉` takes about
`(⌊254 / c⌋ + 1) · (n + 2 · (2^c - 1) + c)` of them. Comparing `t` chunks of `n / t` points
with one MSM over `n` points gives:

| Rows | 2 threads | 4 threads | 8 threads | 16 threads | 32 threads | 64 threads |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 2^14 | 1.11x | 1.24x | 1.37x | 1.59x | 1.91x | 2.23x |
| 2^18 | 1.10x | 1.16x | 1.27x | 1.38x | 1.53x | 1.71x |
| 2^20 | 1.03x | 1.08x | 1.19x | 1.26x | 1.38x | 1.49x |

These are **predictions**, and they assume at least as many columns as threads. The one entry
that can be checked here, 2^14 rows on two threads, predicts 1.11x, and the 16-column
benchmark measures 1.09x.

**Sparse columns gain more than the estimate.** At 2^10 rows, 77% of the Keccak circuit's
advice cells are zero and only 0.7% exceed 64 bits. Zeros cost no point additions, so the
fixed costs per chunk make up most of the work. Cutting a column in two repeats them, which
is why upstream gains almost nothing from a second thread. At 2^12 rows the columns are
fuller, and the gap narrows.

## What else could run in parallel

Time per phase for the Keccak circuit at 2^10 rows, with the upstream scheduling:

| Phase | 1 thread (ms) | 2 threads (ms) | Speed-up |
| --- | ---: | ---: | ---: |
| Grand product commitment | 2429 | 1404 | 1.73x |
| Lookup permuted commitment | 2226 | 1721 | 1.29x |
| Quotient evaluation | 1963 | 1065 | 1.84x |
| Advice commitment | 733 | 716 | 1.02x |
| Multiopen | 278 | 163 | 1.71x |
| Evaluation | 143 | 88 | 1.64x |
| Witness generation | 92 | 92 | 1.00x |
| Quotient commitment | 59 | 34 | 1.72x |
| Advice iFFTs | 47 | 33 | 1.42x |
| Vanishing commitment | 19 | 11 | 1.73x |

- **Lookups** are the best next target. The prover handles one lookup at a time, and sorts
  and matches each input column against its table on a single thread. Different lookups are
  independent within this phase, so they could be permuted in parallel and their
  commitments batched.
- **Grand products** for the lookup and permutation arguments are committed one at a time.
  The lookup products are independent of each other and could use the same batch function.
- **Witness generation** runs on one thread. Regions of a circuit that do not depend on each
  other could be assigned in parallel, but that needs support from the circuit and the
  floor planner.
- **Advice iFFTs** split each transform over the threads. Running whole transforms side by
  side would avoid the synchronisation, but the phase is short.
- **Quotient evaluation** already splits rows over the threads and scales well.

To keep proofs unchanged, randomness has to be drawn in the original order before the
parallel part starts.

## Running it

```sh
# Prover tests
cargo test --release -p halo2_proofs

# Dense circuit
cargo run --release -p prover-bench --bin dense -- --k 14 --columns 16

# zkEVM Keccak circuit
cd keccak-bench
cargo run --release -- --k 10
cargo run --release -- --k 10 --check   # mock prover and cell statistics only
```

Both benchmarks accept `--threads 1,8,32`, `--iterations 20` and `--csv out.csv`. Without
`--threads`, they measure powers of two up to the number of cores.

`keccak-bench` is a separate workspace pinned to Rust 1.100.1, because zkevm-circuits uses
unstable compiler features. Its `.cargo/config.toml` enables them.

```text
halo2_proofs/   the prover, forked from halo2 v0.3.0
prover-bench/   phase timing, statistics and the dense circuit
keccak-bench/   the zkEVM Keccak circuit
results/        raw measurements
```

## Credits and license

`halo2_proofs` was written by the
[Electric Coin Company](https://github.com/zcash/halo2) and
[Privacy & Scaling Explorations](https://github.com/privacy-scaling-explorations/halo2).
This repository leaves out their book and the `halo2` stub crate.

Licensed under either the [Apache License, Version 2.0](LICENSE-APACHE) or the
[MIT license](LICENSE-MIT), at your option, like upstream.
