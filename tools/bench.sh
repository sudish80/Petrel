#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo run --release -p petrel-benchmarks | tee benchmarks/latest.txt
