#!/usr/bin/env bash
# Runs local prechecks for emuforge/frontend and stops at the first failure.
# Run it before every push or `--with-main` release.
#
# With names, runs only those parts: tools/check.sh format clippy android
set -euo pipefail
cd "$(dirname "$0")/.."

step() { echo "check: $*" >&2; "$@"; }

format() { step cargo fmt --check; }

clippy() { step cargo clippy --all-targets --locked -- -D warnings; }

tests() { step cargo test --locked; }

i18n() { step python3 tools/check_i18n.py --scan-ui; }

docs() { step python3 tools/gen-docs-tables.py --check; }

titles() {
  if [[ -d ../nesemu/apps/nesemu-lab ]]; then
    step python3 tools/sync-titles.py --from-repos .. --check
  else
    echo "check: skipping titles sync (sibling emulator repos not present)" >&2
  fi
}

android() {
  local sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
  local ndk=${ANDROID_NDK_HOME:-}
  if [[ -z $ndk && -d $sdk/ndk ]]; then
    ndk=$(find "$sdk/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1 || true)
  fi
  if [[ -z $ndk || ! -d $ndk ]]; then
    if [[ ${explicit_android:-0} == 1 || ${EMUFORGE_REQUIRE_ANDROID:-0} == 1 ]]; then
      echo "check: Android NDK not found (set ANDROID_HOME or ANDROID_NDK_HOME)" >&2
      return 1
    fi
    echo "check: skipping android (Android NDK not installed)" >&2
    return 0
  fi
  if ! command -v cargo-ndk >/dev/null 2>&1; then
    if [[ ${explicit_android:-0} == 1 || ${EMUFORGE_REQUIRE_ANDROID:-0} == 1 ]]; then
      echo "check: cargo-ndk is not installed" >&2
      return 1
    fi
    echo "check: skipping android (cargo-ndk not installed)" >&2
    return 0
  fi
  if ! rustup target list --installed | grep -qx 'aarch64-linux-android'; then
    if [[ ${explicit_android:-0} == 1 || ${EMUFORGE_REQUIRE_ANDROID:-0} == 1 ]]; then
      echo "check: rustup target aarch64-linux-android is not installed" >&2
      return 1
    fi
    echo "check: skipping android (aarch64-linux-android target not installed)" >&2
    return 0
  fi
  step env \
    ANDROID_NDK_HOME="$ndk" \
    ANDROID_NDK_ROOT="$ndk" \
    CMAKE_GENERATOR="${CMAKE_GENERATOR:-Ninja}" \
    cargo ndk -t arm64-v8a -P 30 clippy -p frontend --lib --locked -- -D warnings
}

wasm() {
  if ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then
    if [[ ${explicit_wasm:-0} == 1 ]]; then
      echo "check: rustup target wasm32-unknown-unknown is not installed" >&2
      return 1
    fi
    echo "check: skipping wasm (wasm32-unknown-unknown target not installed)" >&2
    return 0
  fi
  step cargo check --lib --target wasm32-unknown-unknown --locked
  if [[ -f ../emuserver/web-ui/Cargo.toml ]]; then
    step cargo check --manifest-path ../emuserver/Cargo.toml -p emuserver-web --target wasm32-unknown-unknown
  fi
}

parts=(format clippy tests i18n docs titles android wasm)
explicit_android=0
explicit_wasm=0
if (($# == 0)); then
  set -- "${parts[@]}"
else
  for part in "$@"; do
    [[ $part == android ]] && explicit_android=1
    [[ $part == wasm ]] && explicit_wasm=1
  done
fi
for part in "$@"; do
  [[ " ${parts[*]} " == *" $part "* ]] || {
    echo "check: '$part' is not one of: ${parts[*]}" >&2
    exit 2
  }
done
for part in "$@"; do "$part"; done
echo "check: all passed ($*)" >&2
