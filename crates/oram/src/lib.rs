// Copyright (c) Meta Platforms, Inc. and affiliates.
// Copyright 2026 Google LLC
//
// This source code is dual-licensed under either the MIT license found in the
// LICENSE-MIT file in the root directory of this source tree or the Apache
// License, Version 2.0 found in the LICENSE-APACHE file in the root directory of this source tree.
// You may select, at your option, one of the above-listed licenses.

//! Resizable Oblivious Histogram (OSAM) with PRF-routed Path ORAM design.
//!
//! Provides single-tree ([`ObliviousHistogram`]) and multi-core sharded
//! ([`ShardedObliviousHistogram`]) data-oblivious histograms with constant-time
//! memory operations, differential privacy auto-resizing, and configurable key/value schemas.

#![warn(clippy::doc_markdown, rustdoc::all)]
#![allow(clippy::cargo)]

// --- Macros & Timings (Must be defined first for submodules to use them) ---
/// Timing helper for profiling. Compiles to a no-op unless the `profile` feature is enabled.
///
/// When `profile` is disabled, expands to `()` for zero runtime overhead.
#[cfg(feature = "profile")]
#[macro_export]
macro_rules! timing_scope {
    ($accumulator:expr) => {{
        let __start = std::time::Instant::now();
        $crate::TimingGuard {
            start: __start,
            accumulator: $accumulator,
        }
    }};
}

#[cfg(not(feature = "profile"))]
#[macro_export]
macro_rules! timing_scope {
    ($accumulator:expr) => {
        ()
    };
}

/// RAII guard that accumulates elapsed execution duration upon drop.
#[cfg(feature = "profile")]
pub struct TimingGuard<'a> {
    /// Wall-clock start timestamp.
    pub start: std::time::Instant,
    /// Destination duration accumulator.
    pub accumulator: &'a mut std::time::Duration,
}

#[cfg(feature = "profile")]
impl Drop for TimingGuard<'_> {
    fn drop(&mut self) {
        *self.accumulator += self.start.elapsed();
    }
}

// --- Submodules ---
pub mod block;
pub mod metrics;
pub mod oblivious_histogram;
pub mod sharded_oblivious_histogram;

#[doc(hidden)]
pub mod oblivious;

#[doc(hidden)]
pub use crate::oblivious::ct;
pub use crate::oblivious::djbsort;
pub use crate::oblivious_histogram::routing::OramAddress;

// --- Public types ---
/// Logical block or tree capacity type.
pub type Address = u64;
/// Stash occupancy count type.
pub type StashSize = u64;

/// Trait bound for types stored and aggregated as values in the oblivious histogram.
///
/// Invariants: must support constant-time conditional moves (`Cmov`), default/zero initialization,
/// and associative addition (`Add`).
pub trait OramValue:
    cmov::Cmov + Default + Copy + Send + Sync + std::fmt::Debug + std::ops::Add<Output = Self> + 'static
{
}
impl<
        V: cmov::Cmov
            + Default
            + Copy
            + Send
            + Sync
            + std::fmt::Debug
            + std::ops::Add<Output = V>
            + 'static,
    > OramValue for V
{
}

pub use crate::block::{FlowRecord, OramBlock};
pub use crate::metrics::{OramMetrics, ShardedOramMetrics};
pub use crate::oblivious::copy_prefix;
pub use crate::oblivious_histogram::{
    AutoResizeConfig, ObliviousHistogram, SubtreeReadoutOverflow,
};
pub use crate::sharded_oblivious_histogram::ShardedObliviousHistogram;

#[doc(hidden)]
pub mod testing {
    pub use crate::block::OramBlock;
    pub use crate::oblivious_histogram::routing::{address_to_leaf, OramAddress, OramAddressMut};
    pub use crate::oblivious_histogram::stash::ObliviousStash;
    pub use crate::oblivious_histogram::tree::{Bucket, TreeIndex};

    /// Runs the production estimator scan over a caller-provided mock stash.
    pub fn count_matching_blocks<const K: usize>(
        blocks: &[OramBlock<K>],
        height: u64,
        target_leaf: TreeIndex,
        target_epoch: u8,
    ) -> u64 {
        crate::oblivious_histogram::stash::count_matching_blocks_in(
            blocks,
            height,
            target_leaf,
            target_epoch,
        )
    }

    /// Number of RNG words consumed by the epsilon-one discrete-Laplace
    /// sampler.
    pub const DISCRETE_LAPLACE_EPS_ONE_RANDOM_WORDS: usize =
        crate::oblivious_histogram::resize::EPS_ONE_RANDOM_WORDS;

    /// Runs the production epsilon-one discrete-Laplace sampler core from
    /// caller-supplied RNG output.
    ///
    /// This wrapper exists so the binary-level verification harness can make
    /// the sampler's randomness symbolic without exposing resize internals as
    /// part of the public API.
    pub fn discrete_laplace_eps_one_from_words(
        words: &[u64; DISCRETE_LAPLACE_EPS_ONE_RANDOM_WORDS],
    ) -> i64 {
        crate::oblivious_histogram::resize::discrete_laplace_eps_one_from_words(words)
    }
}
