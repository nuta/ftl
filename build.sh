#!/bin/bash
set -eu -o pipefail

RELEASE=${RELEASE:-}
ARCH=${ARCH:-x64}

build_os() {
  export CARGO_TERM_HYPERLINKS=false

  # This is safe (for the time being) because we don't touch SSE/AVX
  # stuff in libcore.
  #
  # TODO: Consider better way to suppress false-positive lints.
  export CARGO_FUTURE_INCOMPAT_REPORT_FREQUENCY=never

  CARGOFLAGS=(
      -Z build-std=core,alloc
      -Z build-std-features=compiler-builtins-mem
      -Z json-target-spec
  )

  if [[ -n "${RELEASE:-}" ]]; then
      CARGOFLAGS+=(--release)
      target="release"
  else
      target="debug"
  fi

  cargo_command=build
  if [[ -n "${CHECK:-}" ]]; then
    cargo_command=check
  fi

  SYSTEM_CARGOFLAGS=("${CARGOFLAGS[@]}")
  if [[ -n "${EMBED_ROOT_DISK:-}" ]]; then
    SYSTEM_CARGOFLAGS+=(--features embed_root_disk)
  fi

  # Build Linux system.
  cargo "${cargo_command}" "${SYSTEM_CARGOFLAGS[@]}" --target libs/ftl/src/arch/$ARCH/user.json \
    --manifest-path system/linux/Cargo.toml

  if [[ "$cargo_command" != "check" ]]; then
    cp target/user/$target/linux_system system.elf
  fi

  if [[ -n "${EMBED_SYSTEM_ELF:-}" ]]; then
    CARGOFLAGS+=(--features embed_system_elf)
  fi

  # Build kernel.
  cargo "${cargo_command}" "${CARGOFLAGS[@]}" --target kernel/src/arch/$ARCH/kernel.json \
    --manifest-path kernel/Cargo.toml

  if [[ "$cargo_command" != "check" ]]; then
    cp target/kernel/$target/kernel ftl.elf

    if [[ "$ARCH" == "arm64" ]]; then
      llvm_bin="$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)/bin"
      "$llvm_bin/llvm-objcopy" -O binary ftl.elf ftl.bin
    fi
  fi
}

build_iso() {
  if [[ "$ARCH" != "x64" ]]; then
    echo "ISO is only supported for x64"
    exit 1
  fi

  echo "Building ISO..."
  mkdir -p isofiles/boot/grub
  cp kernel/src/arch/x64/grub.cfg isofiles/boot/grub/
  cp ftl.elf system.elf isofiles/

  export PATH="$PATH:/opt/homebrew/opt/i686-elf-grub/bin"
  i686-elf-grub-mkrescue -o ftl.iso isofiles
}

main() {
  system/linux/build-disk.sh "$(pwd)/disk.img"
  build_os

  # Build ISO if $ISO is set.
  if [[ -n "${ISO:-}" ]]; then
    build_iso
  fi
}

main
