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

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes128;
use cmov::Cmov;
use etherparse::LaxSlicedPacket;
use oram::ShardedObliviousHistogram;
use pcap::Capture;
use rand::{rngs::StdRng, SeedableRng};
use std::collections::HashMap;
use std::env;
use std::path::Path;
use std::time::Instant;

/// 128-bit keyed fingerprint of (family, src, dst) via AES-CBC-MAC.
///
/// Input: family byte || source address || destination address.
/// IPv4 input is 9 bytes (1 block), IPv6 input is 33 bytes (3 blocks).
/// Returns the full 16-byte CBC-MAC state.
fn fingerprint_flow(prf: &Aes128, family: u8, src: &[u8], dst: &[u8]) -> [u8; 16] {
    let mut state = GenericArray::default();
    let total = 1 + src.len() + dst.len();
    debug_assert!(total <= 33);
    let mut input = [0u8; 33];
    input[0] = family;
    input[1..1 + src.len()].copy_from_slice(src);
    input[1 + src.len()..total].copy_from_slice(dst);

    let full_blocks = total / 16;
    for i in 0..full_blocks {
        let offset = i * 16;
        for j in 0..16 {
            state[j] ^= input[offset + j];
        }
        prf.encrypt_block(&mut state);
    }
    let remainder = total % 16;
    if remainder > 0 {
        let offset = full_blocks * 16;
        for j in 0..remainder {
            state[j] ^= input[offset + j];
        }
        prf.encrypt_block(&mut state);
    }

    let mut result = [0u8; 16];
    result.copy_from_slice(&state);
    result
}

/// Run self-tests for the fingerprint function.
fn fingerprint_self_test() {
    let prf_key: [u8; 16] = [
        0x4d, 0x41, 0x57, 0x49, 0x46, 0x4c, 0x4f, 0x57, 0x46, 0x49, 0x4e, 0x47, 0x45, 0x52, 0x50,
        0x52,
    ];
    let prf = Aes128::new(GenericArray::from_slice(&prf_key));

    let src4 = [10u8, 0, 0, 1];
    let dst4 = [10u8, 0, 0, 2];
    let src6 = [0x20u8, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    let dst6 = [0x20u8, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];

    // Determinism: same input -> same output
    let f1 = fingerprint_flow(&prf, 4, &src4, &dst4);
    let f2 = fingerprint_flow(&prf, 4, &src4, &dst4);
    assert_eq!(f1, f2, "fingerprint must be deterministic");

    let f3 = fingerprint_flow(&prf, 6, &src6, &dst6);
    let f4 = fingerprint_flow(&prf, 6, &src6, &dst6);
    assert_eq!(f3, f4, "IPv6 fingerprint must be deterministic");

    // Directionality: fingerprint(A,B) != fingerprint(B,A)
    let fwd4 = fingerprint_flow(&prf, 4, &src4, &dst4);
    let rev4 = fingerprint_flow(&prf, 4, &dst4, &src4);
    assert_ne!(fwd4, rev4, "IPv4 fingerprint must be directional");

    let fwd6 = fingerprint_flow(&prf, 6, &src6, &dst6);
    let rev6 = fingerprint_flow(&prf, 6, &dst6, &src6);
    assert_ne!(fwd6, rev6, "IPv6 fingerprint must be directional");

    // Domain separation: same address bytes, different family
    // Use src4 padded to 16 bytes as a fake "IPv6 address"
    let mut fake_src6 = [0u8; 16];
    fake_src6[..4].copy_from_slice(&src4);
    let mut fake_dst6 = [0u8; 16];
    fake_dst6[..4].copy_from_slice(&dst4);
    let f_v4 = fingerprint_flow(&prf, 4, &src4, &dst4);
    let f_v6 = fingerprint_flow(&prf, 6, &fake_src6, &fake_dst6);
    assert_ne!(f_v4, f_v6, "IPv4 and IPv6 domains must be separated");

    // Additional: different addresses produce different fingerprints
    let other_dst4 = [10u8, 0, 0, 3];
    let f_other = fingerprint_flow(&prf, 4, &src4, &other_dst4);
    assert_ne!(
        f1, f_other,
        "different destinations must produce different fingerprints"
    );

    println!("All fingerprint self-tests passed.");
}

/// 32-byte record emulating tshark IP conversation statistics (`tshark -q -z conv,ip`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct TSharkConvStats {
    pub frames: u64,
    pub bytes: u64,
    pub start_ts_us: u64,
    pub last_ts_us: u64,
}

impl Default for TSharkConvStats {
    fn default() -> Self {
        Self {
            frames: 0,
            bytes: 0,
            start_ts_us: u64::MAX,
            last_ts_us: 0,
        }
    }
}

impl std::ops::Add for TSharkConvStats {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        let mut start_ts = self.start_ts_us;
        let mut last_ts = self.last_ts_us;

        let start_lt = oram::ct::ct_lt(rhs.start_ts_us, self.start_ts_us);
        start_ts.cmovnz(&rhs.start_ts_us, start_lt);

        let last_gt = oram::ct::ct_lt(self.last_ts_us, rhs.last_ts_us);
        last_ts.cmovnz(&rhs.last_ts_us, last_gt);

        Self {
            frames: self.frames + rhs.frames,
            bytes: self.bytes + rhs.bytes,
            start_ts_us: start_ts,
            last_ts_us: last_ts,
        }
    }
}

impl Cmov for TSharkConvStats {
    fn cmovz(&mut self, value: &Self, condition: u8) {
        self.frames.cmovz(&value.frames, condition);
        self.bytes.cmovz(&value.bytes, condition);
        self.start_ts_us.cmovz(&value.start_ts_us, condition);
        self.last_ts_us.cmovz(&value.last_ts_us, condition);
    }
    fn cmovnz(&mut self, value: &Self, condition: u8) {
        self.frames.cmovnz(&value.frames, condition);
        self.bytes.cmovnz(&value.bytes, condition);
        self.start_ts_us.cmovnz(&value.start_ts_us, condition);
        self.last_ts_us.cmovnz(&value.last_ts_us, condition);
    }
}

fn get_peak_rss_mb() -> f64 {
    #[cfg(target_os = "linux")]
    unsafe {
        let mut rusage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut rusage);
        rusage.ru_maxrss as f64 / 1024.0
    }
    #[cfg(not(target_os = "linux"))]
    {
        0.0
    }
}

fn main() {
    // Self-test mode: validate fingerprint properties without a pcap file
    if env::var("MAWI_SELF_TEST")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
        fingerprint_self_test();
        return;
    }

    println!("========================================================================");
    println!("  Case Study: MAWI Day-in-the-Life Replay (Emulating tshark conv,ip)   ");
    println!("========================================================================");

    let args: Vec<String> = env::args().collect();
    let env_path = env::var("MAWI_DATA_PATH")
        .unwrap_or_else(|_| "data/mawi/mawi_sample_100m.dump".to_string());
    let pcap_path = if args.len() > 1 { &args[1] } else { &env_path };

    if !Path::new(pcap_path).exists() {
        eprintln!("Error: MAWI capture file not found at: {}", pcap_path);
        eprintln!(
            "Please pass the path as an argument or set the MAWI_DATA_PATH environment variable."
        );
        std::process::exit(1);
    }

    // Configure Rayon thread pool: one thread per shard, pinned to physical cores
    let shard_count: usize = env::var("MAWI_SHARDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(16);
    {
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(shard_count)
            .start_handler(|_thread_idx| {
                #[cfg(target_os = "linux")]
                {
                    extern "C" {
                        fn sched_setaffinity(pid: i32, cpusetsize: usize, mask: *const u64) -> i32;
                    }
                    let mut mask = [0u64; 16];
                    let word = _thread_idx / 64;
                    let bit = _thread_idx % 64;
                    mask[word] = 1u64 << bit;
                    unsafe {
                        sched_setaffinity(0, std::mem::size_of_val(&mask), mask.as_ptr());
                    }
                }
            })
            .build_global();
    }

    // Deterministic AES key for flow fingerprinting
    let prf_key: [u8; 16] = [
        0x4d, 0x41, 0x57, 0x49, 0x46, 0x4c, 0x4f, 0x57, 0x46, 0x49, 0x4e, 0x47, 0x45, 0x52, 0x50,
        0x52,
    ];
    let prf = Aes128::new(GenericArray::from_slice(&prf_key));

    println!(
        "[Phase 1] Reading and parsing packets from MAWI archive: {}",
        pcap_path
    );
    let start_parse = Instant::now();
    let mut cap = Capture::from_file(pcap_path).expect("Failed to open pcap capture file");

    let mut packet_records = Vec::new();
    let mut ground_truth: HashMap<[u8; 16], TSharkConvStats> = HashMap::new();
    let mut total_wire_bytes = 0u64;
    let mut accepted_wire_bytes = 0u64;
    let mut skipped_packets = 0usize;
    let mut parsed_count = 0usize;
    let mut ipv4_count = 0u64;
    let mut ipv6_count = 0u64;

    while let Ok(packet) = cap.next_packet() {
        parsed_count += 1;
        if parsed_count % 5_000_000 == 0 {
            println!(
                "    ... parsed {:>10} packets from capture stream ({:.1} MB volume)",
                parsed_count,
                total_wire_bytes as f64 / 1_048_576.0
            );
        }
        let wire_len = packet.header.len as u64;
        total_wire_bytes += wire_len;
        let ts_us =
            (packet.header.ts.tv_sec as u64) * 1_000_000 + (packet.header.ts.tv_usec as u64);
        let data = packet.data;

        // Lax parsing tolerates the 96-byte snap length of MAWI captures
        let sliced =
            LaxSlicedPacket::from_ethernet(data).or_else(|_| LaxSlicedPacket::from_ip(data));

        if let Ok(slice) = sliced {
            let mut key = [0u8; 16];
            let mut found_ip = false;

            if let Some(etherparse::LaxNetSlice::Ipv4(ipv4)) = slice.net {
                let src = ipv4.header().source();
                let dst = ipv4.header().destination();
                key = fingerprint_flow(&prf, 4, &src, &dst);
                ipv4_count += 1;
                found_ip = true;
            } else if let Some(etherparse::LaxNetSlice::Ipv6(ipv6)) = slice.net {
                let src = ipv6.header().source();
                let dst = ipv6.header().destination();
                key = fingerprint_flow(&prf, 6, &src, &dst);
                ipv6_count += 1;
                found_ip = true;
            }

            if found_ip {
                let rec = TSharkConvStats {
                    frames: 1,
                    bytes: wire_len,
                    start_ts_us: ts_us,
                    last_ts_us: ts_us,
                };
                accepted_wire_bytes += wire_len;
                packet_records.push((key, rec));
                let entry = ground_truth
                    .entry(key)
                    .or_insert(TSharkConvStats::default());
                *entry = *entry + rec;
            } else {
                skipped_packets += 1;
            }
        } else {
            skipped_packets += 1;
        }
    }

    let parse_elapsed = start_parse.elapsed();
    let total_packets = packet_records.len();
    let distinct_pairs = ground_truth.len();

    println!("  -> Trace Parsing Completed in {:.2?}", parse_elapsed);
    println!("  -> Valid IP Packets Extracted : {}", total_packets);
    println!("  -> IPv4 Packets              : {}", ipv4_count);
    println!("  -> IPv6 Packets              : {}", ipv6_count);
    println!("  -> Skipped/Non-IP Packets     : {}", skipped_packets);
    println!(
        "  -> Total Captured Volume      : {:.2} MB",
        total_wire_bytes as f64 / 1e6
    );
    println!(
        "  -> Accepted IP Volume         : {:.2} MB",
        accepted_wire_bytes as f64 / 1e6
    );
    println!("  -> Distinct Fingerprints      : {} flows", distinct_pairs);
    println!(
        "  -> Average Flow Length        : {:.2} pkts/flow",
        total_packets as f64 / distinct_pairs as f64
    );

    if total_packets == 0 {
        eprintln!("No valid IP packets extracted from trace. Exiting.");
        return;
    }

    // Dump flow-size histogram (frames-per-flow -> flow count) for distribution fits
    if let Ok(path) = env::var("MAWI_DUMP_FREQ") {
        let mut hist: HashMap<u64, u64> = HashMap::new();
        for stats in ground_truth.values() {
            *hist.entry(stats.frames).or_insert(0) += 1;
        }
        let mut out = String::new();
        let mut keys: Vec<_> = hist.keys().copied().collect();
        keys.sort_unstable();
        for k in keys {
            out.push_str(&format!("{} {}\n", k, hist[&k]));
        }
        std::fs::write(&path, out).expect("failed to write frequency histogram");
        println!("  -> Wrote flow-size histogram to {}", path);
        if env::var("MAWI_FREQ_ONLY")
            .map(|v| v == "1")
            .unwrap_or(false)
        {
            return;
        }
    }

    // Non-oblivious in-memory HashMap baseline over the pre-parsed records
    if env::var("MAWI_HASHMAP_BASELINE")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
        println!("\n[Baseline] Non-oblivious HashMap ingestion of pre-parsed records...");
        let start_hm = Instant::now();
        let mut hm: HashMap<[u8; 16], TSharkConvStats> = HashMap::new();
        for (key, rec) in &packet_records {
            let e = hm.entry(*key).or_insert(TSharkConvStats {
                frames: 0,
                bytes: 0,
                start_ts_us: u64::MAX,
                last_ts_us: 0,
            });
            e.frames += rec.frames;
            e.bytes += rec.bytes;
            e.start_ts_us = e.start_ts_us.min(rec.start_ts_us);
            e.last_ts_us = e.last_ts_us.max(rec.last_ts_us);
        }
        let hm_elapsed = start_hm.elapsed();
        println!(
            "  -> HashMap ingested {} packets ({} flows) in {:.2}s ({:.3} Mpps)",
            total_packets,
            hm.len(),
            hm_elapsed.as_secs_f64(),
            total_packets as f64 / hm_elapsed.as_secs_f64() / 1e6
        );
    }

    // Configure Sharded Path OSAM for real-world workload with 32-byte tshark value.
    // Certified configuration: Z=64, A=20, sweep interval 10, S=256, two-attempt DP auto-resizing.
    let batch_size = 4096;
    const RESIZE_KEYS_PER_LEAF: u64 = 25;
    let start_capacity = 65_536u64;
    let per_shard_quota =
        ShardedObliviousHistogram::<64, 16, 20, 256, TSharkConvStats>::suggested_per_shard_quota(
            batch_size,
            shard_count,
            80,
        );

    let default_passes = if total_packets >= 10_000_000 {
        1
    } else {
        (50_000_000 / total_packets).max(1)
    };

    let num_passes: usize = env::var("MAWI_PASSES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default_passes);

    println!("\n[Phase 2] Initializing Sharded ROGA Telemetry Engine (32-byte conv records)...");
    println!("Configuration:");
    println!("  - Architecture        : Sharded Path OSAM (Z=64, A=20, S=256, {} Shards, 80-bit Security)", shard_count);
    println!(
        "  - Start Capacity      : {} blocks, DP auto-resizing (eps=1, alpha=0.05, two attempts)",
        start_capacity
    );
    println!("  - Value Schema        : 32-byte (frames, bytes, start_ts, last_ts)");
    println!("  - Batch Size          : {} streaming updates", batch_size);
    println!("  - Per-Shard Quota     : {} blocks", per_shard_quota);
    println!(
        "  - Replay Stream Work  : {} passes ({} total packets, target >= 60 seconds)",
        num_passes,
        total_packets * num_passes
    );

    let mut rng = StdRng::seed_from_u64(42);
    let mut sharded = ShardedObliviousHistogram::<64, 16, 20, 256, TSharkConvStats>::new(
        shard_count,
        start_capacity,
        batch_size,
        per_shard_quota,
        &mut rng,
    );
    let leaves = start_capacity / 64;
    let effective_target = RESIZE_KEYS_PER_LEAF * leaves;
    let t_capacity = effective_target / (64 / 4);
    sharded.enable_auto_resize(oram::AutoResizeConfig {
        t_capacity,
        eps: 1.0,
        alpha: 0.05,
        seed: 42 ^ 0x0A00_5000_EAEA,
    });

    println!("\n[Phase 3] Ingesting Extended MAWI Trace Stream (Sustained >= 60s benchmark)...");
    println!(
        "  Time (s) | Pass      | Window Mpps | Window Gbps | Cumulative Mpps | Peak RSS (MB)"
    );
    println!(
        "  ----------------------------------------------------------------------------------"
    );

    let start_ingest = Instant::now();
    let mut window_start = Instant::now();
    let mut window_packets = 0usize;
    let mut window_bytes = 0u64;
    let mut window_mpps_list = Vec::new();
    let mut last_capacity = sharded.total_capacity();
    let mut resize_count = 0usize;
    let mut ingested_packets = 0u64;

    let mut final_gt = ground_truth.clone();
    for pass in 0..num_passes {
        // Offset timestamps per pass for realism
        let pass_offset_us = (pass as u64) * 100_000_000;
        for chunk in packet_records.chunks(batch_size) {
            for (k, v) in chunk {
                let mut shifted_v = *v;
                shifted_v.start_ts_us += pass_offset_us;
                shifted_v.last_ts_us += pass_offset_us;
                sharded.append(k, shifted_v);
            }
            ingested_packets += chunk.len() as u64;
            let cap = sharded.total_capacity();
            if cap != last_capacity {
                resize_count += 1;
                println!(
                    "  [resize #{:2}] t={:8.2}s packet {:>10}: capacity {} -> {} blocks",
                    resize_count,
                    start_ingest.elapsed().as_secs_f64(),
                    ingested_packets,
                    last_capacity,
                    cap
                );
                last_capacity = cap;
            }
        }
        window_packets += total_packets;
        window_bytes += total_wire_bytes;

        // If not pass 0, scale ground truth
        if pass > 0 {
            for (k, v) in &packet_records {
                let mut shifted_v = *v;
                shifted_v.start_ts_us += pass_offset_us;
                shifted_v.last_ts_us += pass_offset_us;
                let entry = final_gt.entry(*k).or_insert(TSharkConvStats::default());
                *entry = *entry + shifted_v;
            }
        }

        let window_elapsed = window_start.elapsed();
        if window_elapsed.as_secs_f64() >= 5.0 || pass == num_passes - 1 {
            let total_elapsed = start_ingest.elapsed();
            let win_mpps = (window_packets as f64) / (window_elapsed.as_secs_f64() * 1e6);
            let win_gbps = (window_bytes as f64 * 8.0) / (window_elapsed.as_secs_f64() * 1e9);
            let cum_mpps =
                ((pass + 1) * total_packets) as f64 / (total_elapsed.as_secs_f64() * 1e6);
            let rss = get_peak_rss_mb();
            window_mpps_list.push(win_mpps);

            println!(
                "  {:7.2}  | {:3}/{:<3}   | {:11.3} | {:11.2} | {:15.3} | {:13.1}",
                total_elapsed.as_secs_f64(),
                pass + 1,
                num_passes,
                win_mpps,
                win_gbps,
                cum_mpps,
                rss
            );

            window_start = Instant::now();
            window_packets = 0;
            window_bytes = 0;
        }
    }
    sharded.flush();
    let ingest_elapsed = start_ingest.elapsed();

    let grand_total_packets = total_packets * num_passes;
    // Charge only the wire bytes of packets that were actually ingested
    let grand_total_bytes = accepted_wire_bytes * (num_passes as u64);
    let pps = (grand_total_packets as f64) / ingest_elapsed.as_secs_f64();
    let mbps = (grand_total_bytes as f64 * 8.0) / (ingest_elapsed.as_secs_f64() * 1_000_000.0);
    let us_per_op = ingest_elapsed.as_micros() as f64 / grand_total_packets as f64;
    let peak_rss = get_peak_rss_mb();

    let mean_mpps = pps / 1e6;
    let variance = if window_mpps_list.len() > 1 {
        let sum_sq: f64 = window_mpps_list
            .iter()
            .map(|&x| (x - mean_mpps).powi(2))
            .sum();
        sum_sq / (window_mpps_list.len() - 1) as f64
    } else {
        0.0
    };
    let std_dev_mpps = variance.sqrt();
    let cv_percent = (std_dev_mpps / mean_mpps) * 100.0;

    println!("\n========================================================================");
    println!("  MAWI SUSTAINED STREAMING REPLAY SUMMARY (>= 60s Execution)");
    println!("========================================================================");
    println!(
        "  -> Total Replay Duration : {:.2} s",
        ingest_elapsed.as_secs_f64()
    );
    println!(
        "  -> Total Packets Ingested: {} packets",
        grand_total_packets
    );
    println!(
        "  -> Total Volume Replayed : {:.2} GB",
        grand_total_bytes as f64 / 1e9
    );
    println!(
        "  -> Mean Throughput       : {:.3} Mpps ({:.2} Gbps line rate)",
        mean_mpps,
        mbps / 1000.0
    );
    println!(
        "  -> Throughput Stability  : std_dev = {:.4} Mpps, CV = {:.2}%",
        std_dev_mpps, cv_percent
    );
    println!("  -> Mean Latency / Packet : {:.3} us/packet", us_per_op);
    println!("  -> Final Peak RSS        : {:.1} MB", peak_rss);
    println!(
        "  -> DP Resizes            : {} (capacity {} -> {} blocks)",
        resize_count,
        start_capacity,
        sharded.total_capacity()
    );

    println!(
        "\n[Phase 4] Verifying complete output against ground truth ({} flows)...",
        final_gt.len()
    );
    let export_start = Instant::now();
    let mut roga_table: HashMap<[u8; 16], TSharkConvStats> = HashMap::with_capacity(final_gt.len());
    // The benchmark consumes every fixed-length shard output. Building a
    // HashMap from the real records is diagnostic verification performed only
    // after the oblivious readout has completed inside the trusted process.
    sharded
        .into_readout_subtree_partitioned(8, 80, |_shard_index, blocks| {
            for block in blocks {
                if block.tag != 0 {
                    let entry = roga_table
                        .entry(block.payload)
                        .or_insert(TSharkConvStats::default());
                    *entry = *entry + block.value;
                }
            }
        })
        .expect("subtree readout inbox overflow");
    let readout_elapsed = export_start.elapsed();
    println!(
        "  -> Exported {} flow records via full readout in {:.2?}",
        roga_table.len(),
        readout_elapsed
    );

    let mut mismatches = 0usize;
    for (key, gt_stat) in &final_gt {
        let matches = roga_table.get(key) == Some(gt_stat);
        if !matches {
            mismatches += 1;
            if mismatches <= 10 {
                eprintln!(
                    "  MISMATCH key {:02x?}: GT={:?}, ROGA={:?}",
                    key,
                    gt_stat,
                    roga_table.get(key)
                );
            }
        }
    }
    let extra_flows = roga_table
        .keys()
        .filter(|k| !final_gt.contains_key(*k))
        .count();
    println!(
        "  -> Checked {} flows: {} mismatches, {} spurious flows",
        final_gt.len(),
        mismatches,
        extra_flows
    );
    assert!(
        mismatches == 0 && extra_flows == 0,
        "Full-output verification failed: {} mismatches, {} spurious flows",
        mismatches,
        extra_flows
    );

    // Top-talker display uses fingerprinted keys that are not interpretable
    // as addresses. Print rank, fingerprint hex, and frame/byte counts only.
    println!("\n[Phase 5] Top 10 Talking Flows by Frame Count...");
    let mut sorted_flows: Vec<([u8; 16], TSharkConvStats)> = final_gt.into_iter().collect();
    sorted_flows.sort_by(|a, b| b.1.frames.cmp(&a.1.frames));

    println!("  Rank | Fingerprint (hex)                | Frames      | Bytes          | Duration (s) | Status");
    println!("  ----------------------------------------------------------------------------------------------------");
    for (idx, (key, gt_stat)) in sorted_flows.iter().take(10).enumerate() {
        let roga_stat = *roga_table.get(key).expect("verified above");
        let all_ok = gt_stat == &roga_stat;
        let status = if all_ok { "OK" } else { "MISMATCH!" };

        let hex: String = key.iter().map(|b| format!("{:02x}", b)).collect();
        let duration_s =
            (gt_stat.last_ts_us.saturating_sub(gt_stat.start_ts_us)) as f64 / 1_000_000.0;

        println!(
            "  {:4} | {} | {:11} | {:14} B | {:10.2} s | {}",
            idx + 1,
            hex,
            gt_stat.frames,
            gt_stat.bytes,
            duration_s,
            status
        );
        assert!(
            all_ok,
            "ROGA stats mismatch for flow {:02x?}: GT={:?}, ROGA={:?}",
            key, gt_stat, roga_stat
        );
    }

    println!("\n========================================================================");
    println!("  MAWI CASE STUDY: ALL FLOWS VERIFIED AGAINST GROUND TRUTH");
    println!("========================================================================");
}
