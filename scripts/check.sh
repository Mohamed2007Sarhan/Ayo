#!/usr/bin/env bash
# Run every automated check that does not need a display or the network.
set -euo pipefail
cd "$(dirname "$0")/.."
echo "== Rust core tests =="; cargo test -p ayo-core --locked
echo "== Frontend typecheck =="; npx tsc --noEmit
echo "== Frontend unit tests =="; npx vitest run
echo "== Frontend production build =="; npm run build >/dev/null && echo "ok"
echo "All checks passed."
