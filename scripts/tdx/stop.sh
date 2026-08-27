#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly script_dir
readonly TDX_ROOT="${TDX_ROOT:-/opt/tdx-roga}"
readonly QEMU_PID_FILE="${TDX_ROOT}/run/qemu.pid"

if [[ ! -r "${QEMU_PID_FILE}" ]]; then
    echo "ROGA TDX guest is not running."
    exit 0
fi

qemu_pid="$(<"${QEMU_PID_FILE}")"
if ! kill -0 "${qemu_pid}" 2>/dev/null; then
    rm -f "${QEMU_PID_FILE}"
    echo "Removed stale QEMU PID file."
    exit 0
fi

bash "${script_dir}/ssh-guest.sh" sudo poweroff || true
for _ in {1..60}; do
    if ! kill -0 "${qemu_pid}" 2>/dev/null; then
        rm -f "${QEMU_PID_FILE}"
        echo "ROGA TDX guest stopped cleanly."
        exit 0
    fi
    sleep 1
done

echo "Guest did not stop within 60 seconds; QEMU PID ${qemu_pid} was left running." >&2
exit 1
