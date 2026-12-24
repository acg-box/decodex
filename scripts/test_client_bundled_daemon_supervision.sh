#!/bin/bash

set -euo pipefail

repository_root="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "$repository_root"

cargo +stable build --locked --bin decodex
build_root=$(cargo +stable metadata --locked --no-deps --format-version 1 | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
DECODEX_TEST_SERVICE="$build_root/debug/decodex" \
	cargo +stable nextest run --locked -p decodex-client --bin decodex-client \
	--run-ignored only --no-tests fail -E 'test(/^startup::tests::process_/)'
