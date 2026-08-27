#!/usr/bin/env bash
set -euo pipefail

readonly TDX_ROOT="${TDX_ROOT:-/opt/tdx-roga}"
readonly QEMU_PID_FILE="${TDX_ROOT}/run/qemu.pid"
readonly HOST_CPU_SET="0-3,36-39"

if [[ ! -r "${QEMU_PID_FILE}" ]]; then
    echo "No QEMU PID file found at ${QEMU_PID_FILE}." >&2
    exit 1
fi

qemu_pid="$(<"${QEMU_PID_FILE}")"
if ! kill -0 "${qemu_pid}" 2>/dev/null; then
    echo "QEMU PID ${qemu_pid} is not running." >&2
    exit 1
fi

for task_dir in /proc/"${qemu_pid}"/task/*; do
    taskset -pc "${HOST_CPU_SET}" "${task_dir##*/}" >/dev/null
done

declare -A vcpu_threads=()
for _ in {1..50}; do
    vcpu_threads=()
    for task_dir in /proc/"${qemu_pid}"/task/*; do
        task_id="${task_dir##*/}"
        task_name="$(<"${task_dir}/comm")"
        if [[ "${task_name}" =~ ^CPU\ ([0-9]+)/KVM$ ]]; then
            vcpu_threads["${BASH_REMATCH[1]}"]="${task_id}"
        fi
    done
    if (( ${#vcpu_threads[@]} == 64 )); then
        break
    fi
    sleep 0.1
done

if (( ${#vcpu_threads[@]} != 64 )); then
    echo "Expected 64 QEMU vCPU threads, found ${#vcpu_threads[@]}." >&2
    exit 1
fi

for guest_cpu in {0..63}; do
    if (( guest_cpu < 32 )); then
        host_cpu=$((guest_cpu + 4))
    else
        host_cpu=$((guest_cpu + 8))
    fi
    taskset -pc "${host_cpu}" "${vcpu_threads[${guest_cpu}]}" >/dev/null
done

echo "Pinned 64 vCPUs to host CPUs 4-35 and 40-71; reserved 0-3 and 36-39 for host/QEMU threads."
