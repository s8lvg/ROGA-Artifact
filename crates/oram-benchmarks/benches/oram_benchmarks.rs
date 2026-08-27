// Copyright 2026 Google LLC
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     https://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

mod bench_support;

/// Canonical benchmark configuration — the single source of truth for the ORAM
/// shape used across every benchmark.
pub const Z: usize = 64;
pub const A: usize = 20;
pub const OVERFLOW: u64 = 256;
pub const LOAD_PERCENT: u64 = 50;
pub const RESIZE_KEYS_PER_LEAF: u64 = 25;

/// Computes the expected distinct keys for a given capacity at standard 50% load factor.
pub const fn distinct_for_capacity(capacity: u64) -> u64 {
    capacity * LOAD_PERCENT / 100
}

/// Computes the minimum power-of-two capacity required to store `domains` distinct keys at 50% load.
pub fn capacity_for_domains(domains: u64) -> u64 {
    (domains * 100 / LOAD_PERCENT).next_power_of_two()
}

/// Converts the certified resize target into the baseline-Z=4 units expected by
/// `AutoResizeConfig`. The effective target is `RESIZE_KEYS_PER_LEAF` times the
/// number of leaves, independent of the bucket width used by the tree.
pub const fn resize_t_capacity(block_capacity: u64, z: usize) -> u64 {
    let leaves = block_capacity / z as u64;
    let effective_target = RESIZE_KEYS_PER_LEAF * leaves;
    let raw_scale = z as u64 / 4;
    let z_scale = if raw_scale == 0 { 1 } else { raw_scale };
    effective_target / z_scale
}

use crate::bench_support::experiments::{
    FixedScaling, ResizeTrajectory, ResizeVsFixed, StateOfTheArt, SweepOverhead, ZaSweep,
};
use crate::bench_support::{BenchmarkReporter, Experiment};

fn print_usage(experiments: &[Box<dyn Experiment>]) {
    println!("ORAM Benchmark Suite CLI");
    println!("========================");
    println!("\nUsage:");
    println!("  oram_benchmarks <experiment_name | all>");
    println!("\nPredefined Experiments:");
    for exp in experiments {
        println!("  - {:<20} : {}", exp.name(), exp.description());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 && args[1] == "--worker" {
        if args.len() < 3 {
            eprintln!("Missing config string for --worker");
            std::process::exit(1);
        }
        std::panic::set_hook(Box::new(|info| {
            eprintln!("WORKER PANIC: {}", info);
        }));
        bench_support::run_worker(&args[2]);
        return;
    }

    let experiments: Vec<Box<dyn Experiment>> = vec![
        Box::new(FixedScaling),
        Box::new(ResizeVsFixed),
        Box::new(ResizeTrajectory),
        Box::new(ZaSweep),
        Box::new(StateOfTheArt),
        Box::new(SweepOverhead),
    ];

    if args.len() > 1 && (args[1] == "--help" || args[1] == "-h" || args[1] == "help") {
        print_usage(&experiments);
        return;
    }

    // Strip cargo-bench harness artifacts if present
    let filtered_args: Vec<String> = args
        .iter()
        .skip(1)
        .filter(|a| *a != "--bench" && *a != "oram_benchmarks" && *a != "--")
        .cloned()
        .collect();

    let target = filtered_args.first().map(|s| s.as_str()).unwrap_or("all");
    let normalized_target = target.replace('-', "_");

    let mut ran_any = false;
    for exp in &experiments {
        if normalized_target == "all" || normalized_target == exp.name() {
            println!("\n========================================================");
            println!("  Running Experiment: {}", exp.name());
            println!("  Description       : {}", exp.description());
            println!("========================================================");

            let mut reporter = BenchmarkReporter::new();
            exp.run(&mut reporter);

            let results_dir = std::env::var("ORAM_BENCH_RESULTS_DIR")
                .unwrap_or_else(|_| "benchmark_results".to_string());
            let csv_path = format!("{results_dir}/{}.csv", exp.name());
            if let Err(e) = reporter.write_csv(&csv_path) {
                eprintln!("Error writing CSV to {}: {}", csv_path, e);
            }
            ran_any = true;
        }
    }

    if !ran_any {
        eprintln!("Unknown experiment or argument: {}", target);
        print_usage(&experiments);
        std::process::exit(1);
    }
}
