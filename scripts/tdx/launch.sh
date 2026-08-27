#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly script_dir
readonly TDX_ROOT="${TDX_ROOT:-/opt/tdx-roga}"
readonly RUN_DIR="${TDX_ROOT}/run"
readonly IMAGE_DIR="${TDX_ROOT}/images"
readonly GUEST_MEMORY="112G"
readonly GUEST_VCPUS="64"
readonly HOST_RESERVE_GIB="6"
readonly REQUIRED_AVAILABLE_KIB="$(((112 + HOST_RESERVE_GIB) * 1024 * 1024))"
readonly QEMU_PID_FILE="${RUN_DIR}/qemu.pid"

if [[ -r "${QEMU_PID_FILE}" ]]; then
    existing_pid="$(<"${QEMU_PID_FILE}")"
    if kill -0 "${existing_pid}" 2>/dev/null; then
        echo "ROGA TDX guest is already running as PID ${existing_pid}." >&2
        exit 1
    fi
    rm -f "${QEMU_PID_FILE}"
fi

available_kib="$(awk '/^MemAvailable:/ { print $2 }' /proc/meminfo)"
if (( available_kib < REQUIRED_AVAILABLE_KIB )); then
    printf 'Need at least 118 GiB of available host memory; currently have %.1f GiB.\n' \
        "$(awk -v kib="${available_kib}" 'BEGIN { print kib / 1024 / 1024 }')" >&2
    exit 1
fi

for required_file in \
    "${IMAGE_DIR}/roga-tdx.qcow2" \
    "${RUN_DIR}/seed.img" \
    /usr/share/ovmf/OVMF.tdx.fd; do
    if [[ ! -r "${required_file}" ]]; then
        echo "Missing required file: ${required_file}" >&2
        exit 1
    fi
done

rm -f \
    "${RUN_DIR}/monitor.sock" \
    "${RUN_DIR}/qmp.sock" \
    "${RUN_DIR}/serial.log"

qemu-system-x86_64 \
    -name roga-tdx,debug-threads=on \
    -accel kvm \
    -cpu host \
    -machine q35,kernel_irqchip=split,confidential-guest-support=tdx,memory-backend=mem0 \
    -object tdx-guest,id=tdx \
    -object memory-backend-ram,id=mem0,size="${GUEST_MEMORY}" \
    -m "${GUEST_MEMORY}" \
    -smp "${GUEST_VCPUS}",sockets=1,cores=32,threads=2 \
    -bios /usr/share/ovmf/OVMF.tdx.fd \
    -nodefaults \
    -no-user-config \
    -display none \
    -vga none \
    -drive file="${IMAGE_DIR}/roga-tdx.qcow2",if=none,id=osdisk,format=qcow2,cache=none,aio=native,discard=unmap \
    -device virtio-blk-pci,drive=osdisk,bootindex=1 \
    -drive file="${RUN_DIR}/seed.img",if=none,id=cloudinit,format=raw,readonly=on \
    -device virtio-blk-pci,drive=cloudinit \
    -netdev user,id=net0,hostfwd=tcp:127.0.0.1:8023-:22 \
    -device virtio-net-pci,netdev=net0 \
    -device virtio-rng-pci \
    -serial file:"${RUN_DIR}/serial.log" \
    -monitor unix:"${RUN_DIR}/monitor.sock",server=on,wait=off \
    -qmp unix:"${RUN_DIR}/qmp.sock",server=on,wait=off \
    -pidfile "${QEMU_PID_FILE}" \
    -daemonize

qemu_pid="$(<"${QEMU_PID_FILE}")"
if ! kill -0 "${qemu_pid}" 2>/dev/null; then
    echo "QEMU exited during launch; inspect ${RUN_DIR}/serial.log." >&2
    exit 1
fi

bash "${script_dir}/pin-vcpus.sh"
echo "ROGA TDX guest started as PID ${qemu_pid}; SSH will become available on 127.0.0.1:8023."
