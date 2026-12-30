#!/bin/bash
set -eu

cmdline=""
if [[ $# -gt 0 ]]; then
  cmdline="ftl.run=\"$1\""
else
  echo "run.sh: No init program specified, using default \"/usr/bin/easybox sh\""
  cmdline="ftl.run=/usr/bin/easybox ftl.arg=sh"
fi

export ARCH=${ARCH:-x64}
./build.sh

qemuflags=()
qemumode="software emulated"
case "$ARCH" in
  x64)
    qemu=qemu-system-x86_64
    qemuflags+=(-machine microvm,acpi=off)
    qemuflags+=(-cpu qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+fsgsbase,+xsave,+xsaveopt,+avx,+avx2,+smep,+smap,+rdrand,+rdtscp)
    qemuflags+=(-kernel ftl.elf -initrd system.elf)
    qemuflags+=(-device isa-debug-exit,iobase=0x501,iosize=0x04)
    ;;
  arm64)
    qemu=qemu-system-aarch64
    qemuflags+=(-machine virt,gic-version=3)
    qemuflags+=(-kernel ftl.bin -initrd system.elf)

    # If you're running on an Arm Mac, enable hardware acceleration.
    if [[ "$(uname -s)" == "Darwin" && "$(uname -m)" == "arm64" ]]; then
      qemuflags+=(-accel hvf -cpu host)
      qemumode="hardware accelerated"
    else
      qemuflags+=(-cpu neoverse-v1)
    fi
    ;;
  *)
    echo "unsupported ARCH: $ARCH"
    exit 1
    ;;
esac

qemuflags+=(-m "${MEMORY:-256}" -smp "${SMP:-1}" -append "$cmdline")
qemuflags+=(--no-reboot -gdb tcp::7778)
qemuflags+=(-d cpu_reset,unimp,guest_errors -D qemu.log)
qemuflags+=(-netdev user,id=net0,hostfwd=tcp:127.0.0.1:30080-:80)
qemuflags+=(-device virtio-net-device,netdev=net0)
qemuflags+=(-object filter-dump,id=filter0,netdev=net0,file=network.pcap)
qemuflags+=(-drive id=blk0,file=disk.img,format=raw,if=none,readonly=on)
if [[ -n "${SCSI:-}" ]]; then
  qemuflags+=(-device virtio-scsi-device,id=scsi0)
  qemuflags+=(-device scsi-hd,bus=scsi0.0,drive=blk0)
else
  qemuflags+=(-device virtio-blk-device,drive=blk0)
fi

if [[ -n "${GUI:-}" ]]; then
  qemuflags+=()
else
  qemuflags+=(-nographic -serial mon:stdio)
fi

set +e
echo
echo "Starting $qemu ($qemumode)"
echo
"$qemu" "${qemuflags[@]}"
