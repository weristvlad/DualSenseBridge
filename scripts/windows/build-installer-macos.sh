#!/usr/bin/env bash
set -euo pipefail

export PATH="/opt/homebrew/bin:$HOME/.cargo/bin:$PATH"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$REPO_ROOT"

CACHE_DIR="$REPO_ROOT/dist/installer-cache"
STAGE_DIR="$REPO_ROOT/dist/installer-stage"
OUT_INSTALLER="$REPO_ROOT/dist/DualSenseBridge-Setup-x64.exe"

mkdir -p "$CACHE_DIR" "$STAGE_DIR"

echo "=== [1/5] Cross-compiling DualSenseBridge.exe (x86_64-pc-windows-gnu release) ==="
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="x86_64-w64-mingw32-gcc" \
RUSTFLAGS="-C link-arg=-static-libgcc" \
cargo build --release -p dualsense-win --target x86_64-pc-windows-gnu

APP_EXE="$REPO_ROOT/target/x86_64-pc-windows-gnu/release/DualSenseBridge.exe"
test -f "$APP_EXE"

echo "=== [2/5] Cross-compiling standalone 64-bit Windows opus.dll (Xiph libopus 1.5.2) ==="
if [ ! -f "$CACHE_DIR/opus-1.5.2.tar.gz" ]; then
    curl --http1.1 -sSL "https://github.com/xiph/opus/archive/refs/tags/v1.5.2.tar.gz" -o "$CACHE_DIR/opus-1.5.2.tar.gz"
fi
if [ ! -f "$CACHE_DIR/opus.dll" ]; then
    OPUS_WORK="$(mktemp -d)"
    tar -xzf "$CACHE_DIR/opus-1.5.2.tar.gz" -C "$OPUS_WORK"
    OPUS_SRC="$(find "$OPUS_WORK" -maxdepth 1 -type d -name 'opus-*' | head -n 1)"
    cmake -S "$OPUS_SRC" -B "$OPUS_WORK/build" \
        -DCMAKE_SYSTEM_NAME=Windows \
        -DCMAKE_SYSTEM_PROCESSOR=AMD64 \
        -DCMAKE_C_COMPILER=x86_64-w64-mingw32-gcc \
        -DCMAKE_RC_COMPILER=x86_64-w64-mingw32-windres \
        -DCMAKE_BUILD_TYPE=Release \
        -DBUILD_SHARED_LIBS=ON \
        -DOPUS_BUILD_SHARED_LIBRARY=ON \
        -DOPUS_BUILD_PROGRAMS=OFF \
        -DOPUS_BUILD_TESTING=OFF \
        -DOPUS_STACK_PROTECTOR=OFF \
        -DOPUS_FORTIFY_SOURCE=OFF \
        -DOPUS_INSTALL_PKG_CONFIG_MODULE=OFF \
        -DOPUS_INSTALL_CMAKE_CONFIG_MODULE=OFF \
        -DCMAKE_C_FLAGS="-DDLL_EXPORT" \
        -DCMAKE_SHARED_LINKER_FLAGS="-static-libgcc"
    cmake --build "$OPUS_WORK/build" -j"$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)"
    OPUS_BUILT="$(find "$OPUS_WORK/build" -name '*opus*.dll' | head -n 1)"
    cp "$OPUS_BUILT" "$CACHE_DIR/opus.dll"
    x86_64-w64-mingw32-strip --strip-unneeded "$CACHE_DIR/opus.dll"
    rm -rf "$OPUS_WORK"
fi

echo "=== [3/5] Verifying PE64 imports & Opus exports (zero MinGW runtime DLL dependencies) ==="
APP_DLLS="$(x86_64-w64-mingw32-objdump -p "$APP_EXE" | awk '/DLL Name:/ {print $3}')"
echo "DualSenseBridge.exe imports:"
echo "$APP_DLLS" | sed 's/^/  - /'
if echo "$APP_DLLS" | grep -qiE 'libgcc|libwinpthread|libstdc\+\+|libssp'; then
    echo "ERROR: DualSenseBridge.exe unexpectedly depends on a MinGW runtime DLL!" >&2
    exit 1
fi

OPUS_DLLS="$(x86_64-w64-mingw32-objdump -p "$CACHE_DIR/opus.dll" | awk '/DLL Name:/ {print $3}')"
echo "opus.dll imports:"
echo "$OPUS_DLLS" | sed 's/^/  - /'
if echo "$OPUS_DLLS" | grep -qiE 'libgcc|libwinpthread|libstdc\+\+|libssp'; then
    echo "ERROR: opus.dll unexpectedly depends on a MinGW runtime DLL!" >&2
    exit 1
fi

OPUS_EXPORTS="$(x86_64-w64-mingw32-objdump -p "$CACHE_DIR/opus.dll")"
for sym in opus_encoder_create opus_encoder_destroy opus_encoder_ctl opus_encode_float opus_decoder_create opus_decoder_destroy opus_decode; do
    if ! grep -qw "$sym" <<<"$OPUS_EXPORTS"; then
        echo "ERROR: opus.dll is missing required export: $sym" >&2
        exit 1
    fi
done
echo "[OK] All 7 Opus C ABI symbols verified in opus.dll!"

echo "=== [4/5] Ensuring official signed usbip-win2 & HidHide installers are cached ==="
GH_HDRS=(-H "Accept: application/vnd.github+json")
if [ -n "${GITHUB_TOKEN:-}" ]; then
    GH_HDRS+=(-H "Authorization: Bearer $GITHUB_TOKEN")
fi
if [ ! -f "$CACHE_DIR/USBip-x64.exe" ]; then
    USBIP_URL="$(curl -sL "${GH_HDRS[@]}" https://api.github.com/repos/vadimgrn/usbip-win2/releases/latest | python3 -c "import sys,json; d=json.load(sys.stdin); print([a['browser_download_url'] for a in d['assets'] if a['name'].endswith('-x64.exe')][0])")"
    curl -sSL "$USBIP_URL" -o "$CACHE_DIR/USBip-x64.exe"
fi
if [ ! -f "$CACHE_DIR/HidHide-x64.exe" ]; then
    HH_URL="$(curl -sL "${GH_HDRS[@]}" https://api.github.com/repos/nefarius/HidHide/releases/latest | python3 -c "import sys,json; d=json.load(sys.stdin); print([a['browser_download_url'] for a in d['assets'] if a['name'].endswith('_x64.exe')][0])")"
    curl -sSL "$HH_URL" -o "$CACHE_DIR/HidHide-x64.exe"
fi

cp -f "$APP_EXE" "$STAGE_DIR/DualSenseBridge.exe"
cp -f "$CACHE_DIR/opus.dll" "$STAGE_DIR/opus.dll"
cp -f "$REPO_ROOT/scripts/windows/setup-windows-deps.ps1" "$STAGE_DIR/setup-windows-deps.ps1"
cp -f "$CACHE_DIR/USBip-x64.exe" "$STAGE_DIR/USBip-x64.exe"
cp -f "$CACHE_DIR/HidHide-x64.exe" "$STAGE_DIR/HidHide-x64.exe"

echo "=== [5/5] Compiling All-in-One Windows x64 Setup Wizard (DualSenseBridge-Setup-x64.exe) ==="
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="x86_64-w64-mingw32-gcc" \
RUSTFLAGS="-C link-arg=-static-libgcc" \
cargo build --manifest-path "$REPO_ROOT/crates/dualsense-installer/Cargo.toml" \
    --release --target x86_64-pc-windows-gnu

BUILT_SETUP="$REPO_ROOT/crates/dualsense-installer/target/x86_64-pc-windows-gnu/release/DualSenseBridge-Setup-x64.exe"
cp -f "$BUILT_SETUP" "$OUT_INSTALLER"

SETUP_DLLS="$(x86_64-w64-mingw32-objdump -p "$OUT_INSTALLER" | awk '/DLL Name:/ {print $3}')"
echo "DualSenseBridge-Setup-x64.exe imports:"
echo "$SETUP_DLLS" | sed 's/^/  - /'
if echo "$SETUP_DLLS" | grep -qiE 'libgcc|libwinpthread|libstdc\+\+|libssp'; then
    echo "ERROR: DualSenseBridge-Setup-x64.exe unexpectedly depends on a MinGW runtime DLL!" >&2
    exit 1
fi

ls -lh "$OUT_INSTALLER"
file "$OUT_INSTALLER"
echo "=== DONE: $OUT_INSTALLER ==="
