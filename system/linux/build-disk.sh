#!/bin/bash
set -eu -o pipefail

ARCH=${ARCH:-x64}
IMAGE=${IMAGE:-ftl}

linux_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
build_dir="$(cd "${linux_dir}/../.." && pwd)/build"
tools_dir="${linux_dir}/tools"

case "${ARCH}" in
  x64)
    rust_target="x86_64-unknown-linux-musl"
    ;;
  arm64)
    rust_target="aarch64-unknown-linux-musl"
    ;;
  *)
    echo "Unsupported architecture: ${ARCH}"
    exit 1
    ;;
esac

build_rust_app() {
  local rootfs="$1"
  local path="$2"
  local name
  name="$(basename "${path}")"

  pushd "${linux_dir}/${path}" >/dev/null
  cargo build --release --target "${rust_target}"
  popd >/dev/null

  mkdir -p "$(dirname "${rootfs}/${path}")"
  cp "${linux_dir}/${path}/target/${rust_target}/release/${name}" "${rootfs}/${path}"
}

build_ftl_disk() {
  local disk_img="$1"
  local rootfs="${build_dir}/rootfs"

  rm -rf "${rootfs}"
  mkdir -p "${rootfs}"

  build_rust_app "${rootfs}" usr/bin/easybox

  bun "${tools_dir}/mkimagefs.ts" "${disk_img}" "${rootfs}"
}

build_container_disk() {
  local disk_img="$1"
  local image_dir="${build_dir}/container-image"

  bun "${tools_dir}/download-container-image.ts" "${IMAGE}" "${image_dir}"
  bun "${tools_dir}/mkimagefs.ts" "${disk_img}" "${image_dir}"/layer-*
}

main() {
  if [[ $# -ne 1 ]]; then
    echo "Usage: $0 <output disk image>"
    exit 1
  fi

  local disk_img="$1"
  if [[ "${IMAGE}" == "ftl" ]]; then
    build_ftl_disk "${disk_img}"
  else
    build_container_disk "${disk_img}"
  fi
}

main "$@"
