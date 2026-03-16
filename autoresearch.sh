#!/bin/bash
set -euo pipefail

# Quick syntax check
cargo check -p benches --bench alloc_bench 2>&1 | tail -5

# Run the allocation benchmark (--bench builds in release mode)
cargo bench --bench alloc_bench 2>&1 | grep "^METRIC"
