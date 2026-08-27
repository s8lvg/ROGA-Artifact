# Vendored evaluation baselines

Only the two oblivious-map baselines reported in the paper are included.

## H2O2RAM

`H2O2RAM/` is based on the authors' USENIX Security 2025 artifact at commit `66d48b9`, with the correctness fixes and Rust/C ABI adapter used for the ROGA evaluation. The upstream artifact is available at <https://github.com/55199789/H2O2RAM> and archived at <https://doi.org/10.5281/zenodo.14998386>. The adapter builds only the map implementation needed by `oram-benchmarks`; upstream standalone benchmark programs are not included. The vendored code is MIT-licensed; see `H2O2RAM/LICENSE`.

## Obliviouslabs ORAM

`obliviouslabs_oram/` contains the upstream map sources from <https://github.com/obliviouslabs/oram> at revision `9a89579b4c305500e3036dbd9c1cd53492a07644`, plus the small C++ and Rust adapter used by the benchmark backend. It is MIT-licensed; see `obliviouslabs_oram/LICENSE`.
