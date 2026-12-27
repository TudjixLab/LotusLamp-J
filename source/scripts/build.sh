#!/usr/bin/env bash
# Сборка на ПК. Никаких удалённых команд или установки.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
work="${LOTUS_BUILD_DIR:-/mnt/e/tmp/LotusLamp-G-build}"
mkdir -p "$work"
export TMPDIR="$work" CARGO_HOME="$work/cargo" CARGO_TARGET_DIR="$work/target"
export CARGO_BUILD_JOBS=6 CARGO_INCREMENTAL=0
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld"
target=aarch64-unknown-linux-musl
app="$CARGO_TARGET_DIR/$target/release/lotuslamp-g"
cargo test --locked --quiet
cargo build --locked --quiet --release --target "$target"
qemu="${QEMU_AARCH64:-$work/emulate/usr/bin/qemu-aarch64}"
if [[ ! -x "$qemu" ]]; then qemu="$(command -v qemu-aarch64)"; fi
python3 tests/rpc.py "$app" "$qemu"
python3 scripts/package.py "$app" "$@"
