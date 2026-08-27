#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly repo_root
readonly trace_dir="${repo_root}/data/mawi"
readonly trace_name="202608191400.pcap"
readonly trace_url="https://mawi.wide.ad.jp/mawi/samplepoint-F/2026/${trace_name}.gz"

mkdir -p "${trace_dir}"
cd "${trace_dir}"

if [[ ! -f "${trace_name}.gz" ]]; then
    curl --fail --location --continue-at - --output "${trace_name}.gz" "${trace_url}"
fi

if [[ ! -f "${trace_name}" ]]; then
    gzip --decompress --keep "${trace_name}.gz"
fi

echo "MAWI trace ready at ${trace_dir}/${trace_name}"
