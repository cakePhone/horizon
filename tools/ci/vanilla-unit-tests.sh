#!/usr/bin/env bash
# The unit tests that need the vanilla data, against what tools/ci/vanilla-data.sh prepared.
#
#   bash tools/ci/vanilla-unit-tests.sh "-p horizon-client -p horizon-client-lib"   # one Cargo run per argument
#
# Run the ordinary library tests, then the focused resource tests that verify ignores.
# Missing data must fail in this lane so a skipped fixture cannot count as coverage.
set -euo pipefail
version=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' research-lock.json | head -1)
resources="$PWD/.local/horizon-client/$version"
for stamp in horizon-prepare.json horizon-resources.json; do
  if [ -z "$version" ] || [ ! -f "$resources/$stamp" ]; then
    echo "::error::no prepared vanilla data at $resources ($stamp missing): the unit tests that need it would pass without running"
    exit 1
  fi
done
scratch=$(mktemp -d "$RUNNER_TEMP/horizon-unit-tests.XXXXXX")
mkdir -p "$scratch/home" "$scratch/launcher" "$scratch/xdg-data" "$scratch/xdg-config"
export HORIZON_TEST_RESOURCES="$resources" HORIZON_HOME="$scratch/home" HORIZON_LAUNCHER_HOME="$scratch/launcher"
export XDG_DATA_HOME="$scratch/xdg-data" XDG_CONFIG_HOME="$scratch/xdg-config"
export HORIZON_NO_AUDIO=1 HORIZON_LAUNCHER_NO_SELF_UPDATE=1 HORIZON_TEST_LOOPBACK=1 RUST_MIN_STACK=16777216
[ $# -gt 0 ] || { echo "::error::no packages named"; exit 1; }
for packages in "$@"; do
  read -ra selection <<< "$packages"
  cargo test --locked "${selection[@]}" --lib
done

run_prepared() {
  local package=$1 target=$2
  shift 2
  local target_flags=(--lib) names=()
  if [[ "$target" == test:* ]]; then
    target_flags=(--test "${target#test:}")
  fi
  mapfile -t names < <(awk -v package="$package" -v target="$target" \
    '$1 == package && $3 == target && $4 == "daily" && $5 == "resources" { print $2 }' "$@")
  if [ "${#names[@]}" -eq 0 ]; then
    echo "::error::no prepared tests for $package ($target)"
    return 1
  fi
  cargo test --locked -p "$package" "${target_flags[@]}" -- --ignored --exact "${names[@]}"
}

policy=tools/ci/ignored-tests
run_prepared horizon-world lib "$policy/daily-horizon-world-audited-resources.txt" \
  "$policy/daily-horizon-world-sniffer-egg.txt"
for suite in streaming_meshes tall_column; do
  run_prepared horizon-client-lib "test:$suite" "$policy/daily-horizon-client-lib-streaming-resources.txt"
done
