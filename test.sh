#!/bin/bash
set -eu

export ARCH=${ARCH:-x64}

if [[ ! -n "${SKIP_BUILD:-}" ]]; then
  ./build.sh
fi

cd tests
bun test --parallel --concurrent
