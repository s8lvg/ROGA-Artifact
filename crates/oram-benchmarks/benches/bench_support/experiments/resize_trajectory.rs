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

use crate::bench_support::experiment::Experiment;
use crate::bench_support::reporter::BenchmarkReporter;
use crate::bench_support::{run_subprocess_bench, DistributionKind};
use crate::{A, OVERFLOW, Z};

pub struct ResizeTrajectory;

impl Experiment for ResizeTrajectory {
    fn name(&self) -> &'static str {
        "resize_trajectory"
    }

    fn description(&self) -> &'static str {
        "Emits per-epoch latency/capacity and distinct-key traces for the resizing figure."
    }

    fn run(&self, reporter: &mut BenchmarkReporter) {
        // Workers inherit this and print TRACE| lines that are parsed into the figure CSVs
        std::env::set_var("ORAM_BENCH_TRACE", "1");
        let domains = 4_000_000usize;
        // Stop before the final right-censored uniform resize epoch. The
        // separate resize_vs_fixed experiment still measures all 2M updates.
        let ops = 1_800_000usize;
        let seed = 7u64;
        let verify_sample = 1_024usize;
        let overflow = OVERFLOW;
        let evict_interval = A as u64;
        let z = Z;
        let powerlaw_s = 1.3f64;
        let start_capacity = 1u64 << 16;
        // Match the N=2^24 fixed-capacity cross-system comparison.
        let fixed_baseline_capacity = 1u64 << 24;

        let runs = [
            (
                DistributionKind::Uniform,
                "oram-fixed",
                fixed_baseline_capacity,
                "OSAM fixed (N=2^24)",
            ),
            (
                DistributionKind::Uniform,
                "oram-resizing",
                start_capacity,
                "OSAM resizing",
            ),
            (
                DistributionKind::Zipf,
                "oram-resizing",
                start_capacity,
                "OSAM resizing",
            ),
            (
                DistributionKind::Distinct,
                "oram-resizing",
                start_capacity,
                "OSAM resizing",
            ),
        ];

        for &(dist, backend_name, cap, label) in &runs {
            let trace = run_subprocess_bench(
                backend_name,
                domains,
                cap,
                z,
                seed,
                1,
                overflow,
                evict_interval,
                ops,
                dist,
                powerlaw_s,
                verify_sample,
                None,
                label,
            );
            reporter.record(trace);
        }
    }
}
