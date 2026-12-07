#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_DIR="$ROOT/apps/DualSenseLab"
BUNDLE="$ROOT/target/DualSenseLab.app"

echo "==> [1/3] Building Rust dualsense-core staticlib (release)..."
cargo build --release --manifest-path "$ROOT/crates/dualsense-core/Cargo.toml" --target-dir "$ROOT/target"

echo "==> [2/3] Building SwiftUI DualSenseLab (release)..."
cd "$APP_DIR"
swift build -c release

BIN_PATH="$(swift build -c release --show-bin-path)/DualSenseLab"

echo "==> [3/3] Packaging macOS .app bundle at $BUNDLE..."
rm -rf "$BUNDLE"
mkdir -p "$BUNDLE/Contents/MacOS" "$BUNDLE/Contents/Resources"
cp "$BIN_PATH" "$BUNDLE/Contents/MacOS/DualSenseLab"

if [[ -f "$APP_DIR/Resources/dualsense.glb" ]]; then
    cp "$APP_DIR/Resources/dualsense.glb" "$BUNDLE/Contents/Resources/dualsense.glb"
fi
if [[ -f "$APP_DIR/Resources/ATTRIBUTION.md" ]]; then
    cp "$APP_DIR/Resources/ATTRIBUTION.md" "$BUNDLE/Contents/Resources/ATTRIBUTION.md"
fi

cat << 'PLIST' > "$BUNDLE/Contents/Info.plist"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>DualSenseLab</string>
    <key>CFBundleIdentifier</key>
    <string>dev.dualsensebridge.DualSenseLab</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>DualSenseLab</string>
    <key>CFBundleDisplayName</key>
    <string>DualSense Lab</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>DualSense Lab captures audio from the DualSense built-in microphone array and 3.5mm headset jack.</string>
    <key>NSBluetoothAlwaysUsageDescription</key>
    <string>DualSense Lab communicates directly with your DualSense controller over Bluetooth HID.</string>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$BUNDLE" 2>/dev/null || true
echo "==> Done! App bundle ready at: $BUNDLE"

if [[ "${1:-}" == "--open" ]]; then
    open "$BUNDLE"
fi
