# Result provenance

`paper/` contains one canonical Intel TDX run used by the paper:

- `raw/`: raw benchmark CSVs and the `TRACE|` records required for the resizing-plot derivation. Compiler output and unrelated workload traces are omitted.
- `reference/`: the paper's non-DRAM comparison columns that are preserved while the TDX measurements are regenerated.
- `plot-data/`: exactly the 15 CSV files consumed by the four evaluation plots.
- `metadata.txt`: host, guest, toolchain, CPU, and source checksums captured with the run.

Run `scripts/generate_paper_data.py` as shown in the root README to reproduce `plot-data/` from `raw/` and `reference/`.

`readout/native-lab89/` is a later, explicitly separate native-host experiment evaluating the final readout implementation at capacities `2^20`, `2^22`, and `2^24`. Its metadata records native execution, affinity, Rayon worker count, compiler version, and the result checksum. It must not be interpreted as a TDX measurement.

The repository intentionally omits intermediate reruns, failed autotuning plans, duplicate result archives, validation copies, and plotting files not referenced by the paper.
