#!/bin/bash
set -eu -o pipefail

RELEASE=${RELEASE:-}
ARCH=${ARCH:-x64}

build_rust_app() {
  local name="$1"
  pushd "apps/${name}" >/dev/null
  cargo build --release --target x86_64-unknown-linux-musl
  popd >/dev/null
  cp "apps/${name}/target/x86_64-unknown-linux-musl/release/${name}" "initfs/bin/${name}"
}

build_default_initfs() {
  rm -rf initfs
  mkdir -p initfs/bin
  build_rust_app easybox
}

build_initfs() {
  local initfs_dir="$1"
  local disk_img="$2"

  local sources=()
  if [[ -n "${IMAGE:-}" ]]; then
    bun tools/download-container-image.ts "${IMAGE}" build/container-image
    sources+=(build/container-image/layer-*)
  fi
  sources+=("${initfs_dir}")

  bun tools/mkimagefs.ts "${disk_img}" "${sources[@]}"
}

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

  # Build system.
  cargo "${cargo_command}" "${CARGOFLAGS[@]}" --target libs/ftl/src/arch/$ARCH/user.json \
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
  if [[ ! -n "${INITFS:-}" ]]; then
    build_default_initfs
  fi

  build_initfs "${INITFS:-initfs}" "$(pwd)/disk.img"
  build_os

  # Build ISO if $ISO is set.
  if [[ -n "${ISO:-}" ]]; then
    build_iso
  fi
}

main
