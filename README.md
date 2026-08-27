# ROGA Artifact

This repository is the artifact for **Differentially Oblivious Resizing for Group-By Aggregations**. It contains the Rust implementation of ROGA, the benchmark configurations used in the paper, the MAWI case study, the Binsec/Rel verification targets, the two evaluated oblivious-map baselines, and the raw and plot-ready results from the reported TDX run.

The repository is deliberately self-contained and separate from the paper's Overleaf repository. It does not contain LaTeX sources, figure-rendering code, build products, exploratory benchmarks, or superseded result directories.

## Repository layout

- `crates/oram`: ROGA implementation and correctness tests.
- `crates/oram-benchmarks`: the paper benchmark driver, MAWI replay, and readout benchmark.
- `scripts`: the exact paper runner, MAWI downloader, plot-data generator, and TDX launch helpers.
- `results/paper`: canonical raw TDX measurements and the CSVs consumed by the paper's plots.
- `results/readout`: the native evaluation-host readout scaling measurement, including capacity `2^24`.
- `third_party`: the patched H2O2RAM baseline and the Obliviouslabs baseline used in the paper.

## Requirements

The ROGA library requires Rust 1.88 or newer. The benchmark coordinator targets Linux because it uses `taskset` and `/proc` for affinity and peak-memory measurement. Plot-data generation requires Python 3.10 or newer and only the standard library.

On Ubuntu, the full baseline and MAWI build uses:

```bash
sudo apt-get install build-essential cmake libtbb-dev libomp-dev \
  libssl-dev libnlopt-dev libpcap-dev pkg-config python3 curl
```

The project sets `-C target-cpu=native` in `.cargo/config.toml`, matching the reported native-code benchmark build. Do not move benchmark binaries between machines with different instruction sets.

## Quick validation

These commands exercise the implementation, its readout tests, and all three benchmark drivers without compiling the optional C++ baselines:

```bash
cargo test -p oram
cargo test -p oram --features profile --lib
cargo check -p oram-benchmarks --benches
```

To also compile the two baselines used in the paper:

```bash
cargo check -p oram-benchmarks --benches \
  --features h2o2ram-baseline,obliviouslabs-baseline
```

## Reproducing the paper benchmarks

First download the exact 15-minute MAWI samplepoint-F trace used for the case study:

```bash
bash scripts/fetch_mawi.sh
```

Then run the complete benchmark sequence:

```bash
bash scripts/run_paper_benchmarks.sh
```

The runner executes exactly these experiment families: `z_a_sweep`, `fixed_scaling`, `resize_vs_fixed`, `resize_trajectory`, `sweep_overhead`, the MAWI replay, and `state_of_the_art`. Aggregate experiments use three isolated trials by default; set `ORAM_BENCH_TRIALS` to change that count. Outputs go to `benchmark_results_paper-reproduction/` and logs and machine metadata to `benchmark_runs/paper-reproduction/`.

The complete run is memory- and time-intensive. The reported measurements were collected in a 64-vCPU Intel TDX guest on an Intel Xeon 6736P host with frequency scaling and turbo disabled. `scripts/tdx/` records that launch and pinning configuration; native execution is suitable for functionality checks but will not reproduce TDX timings exactly.

The synthetic throughput experiments measure the update stream, as described in the evaluation. The MAWI case study additionally performs the complete fixed-schedule subtree-partitioned readout and verifies every emitted flow against a non-oblivious ground truth.

## Reproducing the paper's plot data

The committed inputs and expected plot CSVs can be regenerated without rerunning the expensive benchmarks:

```bash
output_dir="$(mktemp -d)"
python3 scripts/generate_paper_data.py \
  --results-dir results/paper/raw \
  --resize-log results/paper/raw/resize_trajectory.trace \
  --base-data-dir results/paper/reference \
  --output-dir "${output_dir}"
diff -ru results/paper/plot-data "${output_dir}"
```

A successful reproduction produces no `diff` output. See `results/README.md` for the separation between raw measurements, reference columns, derived plot data, and the later readout experiment.

## Readout

`ObliviousHistogram::readout` is the paper's simple reference construction: scan the public tree and overflow stash, obliviously sort, merge equal keys, and compact to a fixed-length output. The faster exact construction, `readout_subtree_partitioned`, exploits the tree invariant that copies of one key lie on one root-to-leaf path. It globally handles only the small upper tree, routes those records into fixed-size public inboxes, and processes independent lower subtrees in parallel. `ShardedObliviousHistogram::into_readout_subtree_partitioned` emits one fixed-length shard result at a time to bound peak memory.

Run the focused scaling benchmark with the same settings as the committed native measurement:

```bash
READOUT_REPEATS=1 \
READOUT_ALGORITHMS=tree-aware,subtree-partitioned \
RAYON_NUM_THREADS=64 \
cargo bench -p oram-benchmarks --bench readout_bench -- \
  2^20 2^22 2^24
```

The benchmark checks exactness after every timed readout. At capacity `2^24`, the committed native-host run took 3.679 seconds for subtree-partitioned readout with 64 Rayon workers; the full results and machine metadata are in `results/readout/native-host/`.

Readout arrays retain a public fixed size and include dummy blocks. A deployment must consume or encrypt the complete array inside the CVM before release; filtering the dummy suffix at the trust boundary would disclose the number of distinct keys.

## Verification

The constant-time verification harness and saved verification results are under `crates/oram/verify`. With [Binsec](https://github.com/binsec/binsec) installed and `pyelftools` from `crates/oram/verify/requirements.txt`, run:

```bash
bash crates/oram/verify/run_binsec.sh
```

## Licensing and vendored code

ROGA is dual-licensed under MIT or Apache-2.0; see `LICENSE-MIT` and `LICENSE-APACHE`. Vendored baselines retain their own licenses. `third_party/README.md` records their upstream revisions and the local integration boundary.
