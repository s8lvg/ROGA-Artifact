#!/usr/bin/env bash
set -u -o pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly repo_root
cd "${repo_root}" || exit 1

readonly run_name="${ROGA_RUN_NAME:-paper-reproduction}"
readonly run_dir="benchmark_runs/${run_name}"
readonly results_dir="benchmark_results_${run_name}"
readonly features="h2o2ram-baseline,obliviouslabs-baseline"
readonly aggregate_trials="${ORAM_BENCH_TRIALS:-3}"
readonly mawi_trace="${MAWI_TRACE:-data/mawi/202608191400.pcap}"
readonly master_log="${run_dir}/master.log"
failed_experiments=()

mkdir -p "${run_dir}" "${results_dir}" target/release/deps
export ORAM_BENCH_RESULTS_DIR="${results_dir}"

# H2O2RAM looks up its precomputed plan beside the benchmark executable.
# Without this file it silently starts its expensive runtime autotuner.
install -m 0644 \
    third_party/H2O2RAM/config/hash_map.bin48 \
    target/release/deps/hash_map.bin48

log_status() {
    printf '[%s] %s\n' "$(date --iso-8601=seconds)" "$*" | tee -a "${master_log}"
}

run_benchmark() {
    local experiment="$1"
    local trials="$2"
    local experiment_log="${run_dir}/${experiment}.log"

    log_status "START ${experiment} (${trials} trial(s))"
    if ORAM_BENCH_TRIALS="${trials}" cargo bench \
        --features "${features}" \
        --bench oram_benchmarks -- "${experiment}" \
        >"${experiment_log}" 2>&1; then
        log_status "DONE  ${experiment}"
    else
        local status=$?
        failed_experiments+=("${experiment}:${status}")
        log_status "FAIL  ${experiment} (exit ${status}; see ${experiment_log})"
    fi
}

run_mawi_case_study() {
    local compile_log="${run_dir}/mawi_compile.log"
    local case_log="${run_dir}/mawi_case_study.log"

    if [[ ! -r "${mawi_trace}" ]]; then
        failed_experiments+=("mawi_trace:not_found")
        log_status "FAIL  mawi_case_study (missing ${mawi_trace}; run scripts/fetch_mawi.sh)"
        return
    fi

    log_status "START mawi_case_study (16 shards, full replay and readout)"
    cargo bench --bench mawi_replay --no-run >"${compile_log}" 2>&1
    local status=$?
    if ((status != 0)); then
        failed_experiments+=("mawi_compile:${status}")
        log_status "FAIL  mawi_case_study compile (exit ${status}; see ${compile_log})"
        return
    fi

    local mawi_binary
    mawi_binary=$(find target/release/deps -maxdepth 1 -type f -name 'mawi_replay-*' \
        -executable -printf '%T@ %p\n' | sort -nr | head -n 1 | cut -d' ' -f2-)
    if [[ -z "${mawi_binary}" ]]; then
        failed_experiments+=("mawi_binary:not_found")
        log_status "FAIL  mawi_case_study executable not found"
        return
    fi

    if MAWI_SHARDS=16 taskset -c 0-15 \
        "${mawi_binary}" "${mawi_trace}" >"${case_log}" 2>&1; then
        log_status "DONE  mawi_case_study"
    else
        local status=$?
        failed_experiments+=("mawi_case_study:${status}")
        log_status "FAIL  mawi_case_study (exit ${status}; see ${case_log})"
    fi
}

{
    echo "run_name=${run_name}"
    echo "started=$(date --iso-8601=seconds)"
    echo "host=$(hostname)"
    echo "kernel=$(uname -srmo)"
    echo "rustc=$(rustc --version)"
    echo "cargo=$(cargo --version)"
    echo "features=${features}"
    echo "aggregate_trials=${aggregate_trials}"
    echo "results_dir=${results_dir}"
    lscpu
    sha256sum Cargo.lock crates/oram/src/oblivious_histogram/mod.rs \
        crates/oram/src/sharded_oblivious_histogram/mod.rs \
        crates/oram-benchmarks/benches/mawi_replay.rs \
        crates/oram-benchmarks/benches/oram_benchmarks.rs
} >"${run_dir}/metadata.txt" 2>&1

log_status "Paper benchmark reproduction started; CSVs go to ${results_dir}"
run_benchmark z_a_sweep "${aggregate_trials}"
run_benchmark fixed_scaling "${aggregate_trials}"
run_benchmark resize_vs_fixed "${aggregate_trials}"

# This run emits the 1,000-operation windows used by the resizing plot.
export ORAM_BENCH_TRACE_WINDOW_OPS=1000
run_benchmark resize_trajectory 1
unset ORAM_BENCH_TRACE_WINDOW_OPS

run_benchmark sweep_overhead "${aggregate_trials}"
run_mawi_case_study
run_benchmark state_of_the_art "${aggregate_trials}"

if ((${#failed_experiments[@]} == 0)); then
    log_status "ALL DONE"
else
    log_status "DONE WITH FAILURES: ${failed_experiments[*]}"
    exit 1
fi
