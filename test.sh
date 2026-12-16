#!/bin/bash
set -eu

export ARCH=${ARCH:-x64}

if [[ ! -n "${SKIP_BUILD:-}" ]]; then
  ./build.sh
fi

bun test --parallel --concurrent tests
