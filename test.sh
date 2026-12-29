#!/bin/bash
set -eu

export ARCH=${ARCH:-x64}

if [[ ! -n "${SKIP_BUILD:-}" ]]; then
  ./build.sh
fi

# Prewarm Go caches to avoid test timeouts.
prewarmed=build/boot2go-tests/prewarmed
if [[ ! -e "$prewarmed" ]]; then
  echo "Prewarming Go ..."
  goarch=arm64
  if [[ "$ARCH" == "x64" ]]; then
    goarch=amd64
  fi

  echo "package main" | go run golang.org/x/tools/cmd/goimports@v0.30.0 >/dev/null
  CGO_ENABLED=0 GOOS=linux GOARCH=$goarch go build net/http
  mkdir -p build/boot2go-tests
  touch "$prewarmed"
fi

cd tests
bun test --parallel --concurrent --timeout 30000
