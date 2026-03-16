#!/bin/bash
set -euo pipefail
# Run core tokio lib tests — suppress success output, only show errors
cargo test -p tokio --lib -- --quiet 2>&1 | tail -20
