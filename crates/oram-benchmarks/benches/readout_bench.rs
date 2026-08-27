// Copyright 2026 The ROGA Authors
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

use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

use oram::ObliviousHistogram;
use rand::{rngs::StdRng, SeedableRng};

const REPEATS: usize = 3;

fn repeats() -> usize {
    std::env::var("READOUT_REPEATS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(REPEATS)
        .max(1)
}

fn algorithms() -> Vec<String> {
    std::env::var("READOUT_ALGORITHMS")
        .unwrap_or_else(|_| "subtree-partitioned".to_owned())
        .split(',')
        .map(str::trim)
        .filter(|name| matches!(*name, "global-sort" | "tree-aware" | "subtree-partitioned"))
        .map(str::to_owned)
        .collect()
}

fn capacities() -> Vec<u64> {
    let parsed: Vec<u64> = std::env::args()
        .skip(1)
        .filter(|arg| arg != "--bench" && arg != "--")
        .map(|arg| {
            let exponent = arg.strip_prefix("2^").unwrap_or(&arg);
            if exponent == arg {
                arg.parse().expect("capacity must be an integer or 2^k")
            } else {
                1u64 << exponent.parse::<u32>().expect("invalid capacity exponent")
            }
        })
        .collect();
    if parsed.is_empty() {
        vec![1 << 10, 1 << 12, 1 << 14]
    } else {
        parsed
    }
}

fn main() {
    let mut rows = Vec::new();
    let repeats = repeats();
    let algorithms = algorithms();
    assert!(
        !algorithms.is_empty(),
        "READOUT_ALGORITHMS selected no known implementation"
    );
    println!("algorithm,capacity,output_slots,distinct_keys,mean_ms,ns_per_output_slot");

    for capacity in capacities() {
        let distinct = (capacity / 4) as usize;
        let mut rng = StdRng::seed_from_u64(0x524f_4741 ^ capacity);
        let mut histogram = ObliviousHistogram::<64, 16, 20, 256>::new(capacity, &mut rng);

        for key in 0..distinct as u128 {
            let bytes = key.to_be_bytes();
            histogram.append(&bytes, 1);
            histogram.append(&bytes, 1);
        }

        for algorithm in &algorithms {
            let mut elapsed = Vec::with_capacity(repeats);
            let mut output_slots = 0usize;
            for _ in 0..repeats {
                let start = Instant::now();
                let output = if algorithm == "global-sort" {
                    black_box(histogram.readout())
                } else if algorithm == "tree-aware" {
                    black_box(histogram.readout_tree_aware())
                } else {
                    black_box(
                        histogram
                            .readout_subtree_partitioned(8, 80)
                            .expect("subtree inbox overflow"),
                    )
                };
                let duration = start.elapsed();
                output_slots = output.len();

                let real: Vec<_> = output.iter().filter(|block| block.tag != 0).collect();
                assert_eq!(real.len(), distinct);
                assert!(real.iter().all(|block| block.value == 2));
                let mut keys: Vec<_> = real.iter().map(|block| block.payload).collect();
                keys.sort_unstable();
                keys.dedup();
                assert_eq!(keys.len(), distinct);
                elapsed.push(duration.as_secs_f64());
            }

            let mean_seconds = elapsed.iter().sum::<f64>() / elapsed.len() as f64;
            let mean_ms = mean_seconds * 1_000.0;
            let ns_per_slot = mean_seconds * 1e9 / output_slots as f64;
            let row = format!(
                "{algorithm},{capacity},{output_slots},{distinct},{mean_ms:.3},{ns_per_slot:.3}"
            );
            println!("{row}");
            rows.push(row);
        }
    }

    let results_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("benchmark_results");
    std::fs::create_dir_all(&results_dir).expect("create benchmark_results");
    let mut file = std::fs::File::create(results_dir.join("readout_scaling.csv"))
        .expect("create readout benchmark CSV");
    writeln!(
        file,
        "algorithm,capacity,output_slots,distinct_keys,mean_ms,ns_per_output_slot"
    )
    .expect("write CSV header");
    for row in rows {
        writeln!(file, "{row}").expect("write CSV row");
    }
}
