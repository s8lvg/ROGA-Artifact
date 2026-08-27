#!/usr/bin/env bash
set -euo pipefail

readonly TDX_ROOT="${TDX_ROOT:-/opt/tdx-roga}"

exec ssh \
    -i "${TDX_ROOT}/ssh/roga_tdx" \
    -p 8023 \
    -o IdentitiesOnly=yes \
    -o StrictHostKeyChecking=accept-new \
    -o UserKnownHostsFile="${TDX_ROOT}/ssh/known_hosts" \
    roga@127.0.0.1 \
    "$@"
