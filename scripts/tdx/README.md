# TDX benchmark environment

These files record the 64-vCPU, 112-GiB Intel TDX guest configuration used for the paper rerun. They assume a TDX-capable Linux host with QEMU's TDX support and OVMF firmware installed.

By default, host state lives under `/opt/tdx-roga`:

```text
/opt/tdx-roga/images/roga-tdx.qcow2
/opt/tdx-roga/run/seed.img
/opt/tdx-roga/ssh/roga_tdx
```

Set `TDX_ROOT` to use another location. Before creating the cloud-init seed, render your own public key into the template:

```bash
mkdir -p "${TDX_ROOT:-/opt/tdx-roga}/run"
sed "s|@SSH_PUBLIC_KEY@|$(cat ~/.ssh/id_ed25519.pub)|" \
  scripts/tdx/user-data.template.yaml > /tmp/roga-user-data.yaml
cloud-localds "${TDX_ROOT:-/opt/tdx-roga}/run/seed.img" \
  /tmp/roga-user-data.yaml scripts/tdx/meta-data.yaml
```

Launch, connect, and stop the guest with:

```bash
sudo bash scripts/tdx/launch.sh
bash scripts/tdx/ssh-guest.sh
sudo bash scripts/tdx/stop.sh
```

`launch.sh` verifies available memory and pins the 64 guest vCPUs to host CPUs 4–35 and 40–71, reserving CPUs 0–3 and 36–39 for QEMU and host work. The mapping matches the 72-logical-CPU evaluation system and must be adapted for a different topology.
