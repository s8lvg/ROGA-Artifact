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

pub mod hashmap;
pub mod oram_backend;

#[cfg(feature = "h2o2ram-baseline")]
pub mod h2o2ram;

#[cfg(feature = "obliviouslabs-baseline")]
pub mod obliviouslabs_oram;

use crate::bench_support::interface::OramBenchBackend;
use oram::{ObliviousHistogram, ShardedObliviousHistogram};
use rand::{rngs::StdRng, SeedableRng};

/// Expands supported (Z, A, S) configurations for `oram-fixed` to satisfy const generics
/// for `ZaSweep` and standard benchmarks without exploding the Cartesian product.
macro_rules! match_fixed_z_a_s {
    ($z:expr, $a:expr, $s:expr, $mac:ident) => {
        match ($z, $a, $s) {
            // Z = 16 (for ZaSweep)
            (16, 4, 256) => Ok($mac!(16, 4, 256)),
            (16, 8, 256) => Ok($mac!(16, 8, 256)),
            (16, 12, 256) => Ok($mac!(16, 12, 256)),
            (16, 16, 256) => Ok($mac!(16, 16, 256)),
            (16, 20, 256) => Ok($mac!(16, 20, 256)),
            (16, 24, 256) => Ok($mac!(16, 24, 256)),
            (16, 28, 256) => Ok($mac!(16, 28, 256)),
            (16, 32, 256) => Ok($mac!(16, 32, 256)),

            // Z = 32 (for ZaSweep)
            (32, 8, 256) => Ok($mac!(32, 8, 256)),
            (32, 12, 256) => Ok($mac!(32, 12, 256)),
            (32, 16, 256) => Ok($mac!(32, 16, 256)),
            (32, 20, 256) => Ok($mac!(32, 20, 256)),
            (32, 24, 256) => Ok($mac!(32, 24, 256)),
            (32, 28, 256) => Ok($mac!(32, 28, 256)),
            (32, 32, 256) => Ok($mac!(32, 32, 256)),
            (32, 40, 256) => Ok($mac!(32, 40, 256)),
            (32, 46, 256) => Ok($mac!(32, 46, 256)),
            (32, 48, 256) => Ok($mac!(32, 48, 256)),
            (32, 52, 256) => Ok($mac!(32, 52, 256)),
            (32, 58, 256) => Ok($mac!(32, 58, 256)),
            (32, 64, 256) => Ok($mac!(32, 64, 256)),

            // Z = 64 (for ZaSweep, includes the certified A=20 and A=16 settings)
            (64, 8, 256) => Ok($mac!(64, 8, 256)),
            (64, 12, 256) => Ok($mac!(64, 12, 256)),
            (64, 16, 256) => Ok($mac!(64, 16, 256)),
            (64, 20, 256) => Ok($mac!(64, 20, 256)),
            (64, 24, 256) => Ok($mac!(64, 24, 256)),
            (64, 28, 256) => Ok($mac!(64, 28, 256)),
            (64, 32, 256) => Ok($mac!(64, 32, 256)),
            (64, 40, 256) => Ok($mac!(64, 40, 256)),
            (64, 48, 256) => Ok($mac!(64, 48, 256)),
            (64, 64, 256) => Ok($mac!(64, 64, 256)),
            (64, 80, 256) => Ok($mac!(64, 80, 256)),
            (64, 96, 256) => Ok($mac!(64, 96, 256)),
            (64, 103, 256) => Ok($mac!(64, 103, 256)),
            (64, 116, 256) => Ok($mac!(64, 116, 256)),
            (64, 130, 256) => Ok($mac!(64, 130, 256)),
            (64, 144, 256) => Ok($mac!(64, 144, 256)),
            (64, 160, 256) => Ok($mac!(64, 160, 256)),
            (64, 176, 256) => Ok($mac!(64, 176, 256)),

            _ => Err(format!(
                "Unsupported (Z={}, A={}, S={}) for oram-fixed. See ZaSweep and canonical benchmarks for supported configurations.",
                $z, $a, $s
            )),
        }
    };
}

pub struct BackendConfig<'a> {
    pub name: &'a str,
    pub capacity: u64,
    pub z: usize,
    pub seed: u64,
    pub cores: usize,
    pub overflow: u64,
    pub evict_interval: u64,
    pub batch_size: Option<usize>,
}

/// Instantiates a concrete `OramBenchBackend` from one worker configuration.
///
/// Enforces minimum capacity (>= 65536) for tree-based ORAMs to avoid degenerate linear sweep fallbacks.
pub fn create_backend(config: BackendConfig<'_>) -> Result<Box<dyn OramBenchBackend>, String> {
    let BackendConfig {
        name,
        capacity,
        z,
        seed,
        cores,
        overflow,
        evict_interval,
        batch_size,
    } = config;
    if name != "hashmap" && !name.contains("h2o2ram") {
        assert!(
            capacity >= 65536,
            "ORAM capacity must be at least 65536 to avoid linear sweep fallback (got {}) for backend {}",
            capacity,
            name
        );
    }
    let a_val = evict_interval as usize;
    let s_val = overflow as usize;

    match name {
        "hashmap" => Ok(Box::new(hashmap::HashMapBenchWrapper::new("HashMap"))),
        "oram-fixed" => {
            let mut rng = StdRng::seed_from_u64(seed ^ capacity ^ 0x05A0_5001);

            macro_rules! make_fixed {
                ($z_val:expr, $a_val:expr, $s_val:expr) => {{
                    let h =
                        ObliviousHistogram::<$z_val, 16, $a_val, $s_val>::new(capacity, &mut rng);
                    Box::new(oram_backend::OramBenchWrapper::new_single(
                        format!("ORAM fixed (Z={}, A={}, S={})", $z_val, $a_val, $s_val),
                        h,
                    )) as Box<dyn OramBenchBackend>
                }};
            }

            match_fixed_z_a_s!(z, a_val, s_val, make_fixed)
        }
        "oram-resizing" => {
            let mut rng = StdRng::seed_from_u64(seed ^ 0x0A00_5000);

            macro_rules! make_resizing {
                ($z_val:expr, $a_val:expr, $s_val:expr) => {{
                    let h =
                        ObliviousHistogram::<$z_val, 16, $a_val, $s_val>::new(capacity, &mut rng);
                    let h = configure_resizing_osam(h, seed);
                    Box::new(oram_backend::OramBenchWrapper::new_single(
                        format!("ORAM resizing (Z={}, A={}, S={})", $z_val, $a_val, $s_val),
                        h,
                    )) as Box<dyn OramBenchBackend>
                }};
            }

            match (z, a_val, s_val) {
                (64, 20, 256) => Ok(make_resizing!(64, 20, 256)),
                (64, 16, 256) => Ok(make_resizing!(64, 16, 256)),
                _ => Err(format!(
                    "Unsupported (Z={}, A={}, S={}) for oram-resizing; only canonical configurations are compiled.",
                    z, a_val, s_val
                )),
            }
        }
        "sharded-oram" => {
            let shard_count = cores.max(1);
            let frontend_count = cores.max(1);
            let batch_size = batch_size.unwrap_or_else(|| (shard_count * 4096).max(4096));
            let mut rng = StdRng::seed_from_u64(seed);

            macro_rules! make_sharded {
                ($z_val:expr, $a_val:expr, $s_val:expr) => {{
                    let per_shard_quota =
                        ShardedObliviousHistogram::<$z_val, 16, $a_val, $s_val>::suggested_per_shard_quota_with_frontends(
                            batch_size,
                            shard_count,
                            80,
                            frontend_count,
                        );
                    let hist = ShardedObliviousHistogram::<$z_val, 16, $a_val, $s_val>::new_with_frontends(
                        shard_count,
                        capacity,
                        batch_size,
                        per_shard_quota,
                        frontend_count,
                        &mut rng,
                    );
                    Box::new(oram_backend::OramBenchWrapper::new_sharded(
                        format!(
                            "Sharded ORAM (Z={}, A={}, S={}, Shards={}, B={})",
                            $z_val, $a_val, $s_val, shard_count, batch_size
                        ),
                        hist,
                    )) as Box<dyn OramBenchBackend>
                }};
            }

            match (z, a_val, s_val) {
                (64, 20, 256) => Ok(make_sharded!(64, 20, 256)),
                (64, 16, 256) => Ok(make_sharded!(64, 16, 256)),
                _ => Err(format!(
                    "Unsupported (Z={}, A={}, S={}) for sharded-oram; only canonical configurations are compiled.",
                    z, a_val, s_val
                )),
            }
        }
        "sharded-oram-resizing" => {
            let shard_count = (cores * 2).clamp(4, 64);
            let batch_size = batch_size.unwrap_or_else(|| (shard_count * 512).max(4096));
            let mut rng = StdRng::seed_from_u64(seed);

            macro_rules! make_sharded_resizing {
                ($z_val:expr, $a_val:expr, $s_val:expr) => {{
                    let per_shard_quota =
                        ShardedObliviousHistogram::<$z_val, 16, $a_val, $s_val>::suggested_per_shard_quota(
                            batch_size,
                            shard_count,
                            80,
                        );
                    let mut hist = ShardedObliviousHistogram::<$z_val, 16, $a_val, $s_val>::new(
                        shard_count,
                        capacity,
                        batch_size,
                        per_shard_quota,
                        &mut rng,
                    );
                    let start_cap = hist.total_capacity();
                    let t_capacity = crate::resize_t_capacity(start_cap, $z_val);
                    hist.enable_auto_resize(oram::AutoResizeConfig {
                        t_capacity,
                        eps: 1.0,
                        alpha: 0.05,
                        seed: seed ^ 0x0A00_5000_EAEA,
                    });
                    Box::new(oram_backend::OramBenchWrapper::new_sharded(
                        format!(
                            "Sharded Resizing OSAM (Z={}, A={}, S={}, B={})",
                            $z_val, $a_val, $s_val, batch_size
                        ),
                        hist,
                    )) as Box<dyn OramBenchBackend>
                }};
            }

            match (z, a_val, s_val) {
                (64, 20, 256) => Ok(make_sharded_resizing!(64, 20, 256)),
                (64, 16, 256) => Ok(make_sharded_resizing!(64, 16, 256)),
                _ => Err(format!(
                    "Unsupported (Z={}, A={}, S={}) for sharded-oram-resizing; only canonical configurations are compiled.",
                    z, a_val, s_val
                )),
            }
        }
        #[cfg(feature = "h2o2ram-baseline")]
        "h2o2ram-oram" => Ok(Box::new(h2o2ram::H2O2RamBenchWrapper::new(
            "H2O2RAM",
            capacity,
            cores as u32,
        ))),
        #[cfg(feature = "h2o2ram-baseline")]
        "h2o2ram-oram-kv" => Ok(Box::new(h2o2ram::H2O2RamBenchWrapper::new_kv(
            "H2O2RAM (key+value)",
            capacity,
            cores as u32,
        ))),
        #[cfg(feature = "obliviouslabs-baseline")]
        "obliviouslabs-oram" => Ok(Box::new(obliviouslabs_oram::ParOMapBenchWrapper::new(
            "obliviouslabs/ParOMap",
            capacity as u32,
            cores as u32,
        ))),
        _ => Err(format!("Unknown backend: {}", name)),
    }
}

/// Configures auto-resizing OSAM parameters scaled by bucket capacity `Z`.
fn configure_resizing_osam<const Z: usize, const A: usize, const S: usize>(
    mut h: ObliviousHistogram<Z, 16, A, S>,
    seed: u64,
) -> ObliviousHistogram<Z, 16, A, S> {
    let start_cap = h.capacity();
    let t_capacity = crate::resize_t_capacity(start_cap, Z);

    let cfg = oram::AutoResizeConfig {
        t_capacity,
        eps: 1.0,
        alpha: 0.05,
        seed: seed ^ 0x0A00_5000_EAEA,
    };
    h.enable_auto_resize(cfg);
    h
}
