#!/bin/bash
set -euo pipefail

# Run the allocation benchmark (bench profile = optimized)
cargo bench --bench alloc_bench 2>&1 | grep "^METRIC"
