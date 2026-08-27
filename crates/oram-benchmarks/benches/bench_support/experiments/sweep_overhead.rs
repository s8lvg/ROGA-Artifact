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
use crate::{capacity_for_domains, A, OVERFLOW, Z};

pub struct SweepOverhead;

impl Experiment for SweepOverhead {
    fn name(&self) -> &'static str {
        "sweep_overhead"
    }

    fn description(&self) -> &'static str {
        "A/B measures the lazy sweep migration overhead by pinning the sweep window active."
    }

    fn run(&self, reporter: &mut BenchmarkReporter) {
        let domains = 4_000_000usize;
        let ops = 2_000_000usize;
        let seed = 7u64;
        let verify_sample = 1_024usize;
        let capacity = capacity_for_domains(domains as u64);

        for &(force, label) in &[
            ("0", "OSAM fixed (steady state)"),
            ("1", "OSAM fixed (sweep window pinned)"),
        ] {
            std::env::set_var("ORAM_BENCH_FORCE_SWEEP", force);
            let trace = run_subprocess_bench(
                "oram-fixed",
                domains,
                capacity,
                Z,
                seed,
                1,
                OVERFLOW,
                A as u64,
                ops,
                DistributionKind::Uniform,
                1.0,
                verify_sample,
                None,
                label,
            );
            reporter.record(trace);
        }
        std::env::remove_var("ORAM_BENCH_FORCE_SWEEP");
    }
}
