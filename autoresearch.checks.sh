#!/bin/bash
set -euo pipefail
# Run core tokio lib tests with full features — suppress success output, only show errors
cargo test -p tokio --lib --features full -- --quiet 2>&1 | tail -20
