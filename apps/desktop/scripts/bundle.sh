#!/usr/bin/env bash
# Builds the Rune desktop app as a macOS bundle plus the archive the updater
# downloads:
#
#   target/release/bundle/onlydiffs.app
#   target/release/bundle/onlydiffs-<arch>.app.tar.gz
#
# The agents in agents/ (scripts/build-agents.sh) go in Contents/Resources/agents,
# for the app to upload to SSH hosts. ONLYDIFFS_REQUIRE_AGENTS=1 refuses to bundle
# without all four, as a release must not ship a host platform nobody can reach.
#
# With TAURI_SIGNING_PRIVATE_KEY (and _PASSWORD) set, it also writes the
# archive's `.sig`, using the Tauri CLI as a standalone signer. Without a `.sig`
# no installed copy will take the update.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"

version=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
arch=$(uname -m)
[ "$arch" = arm64 ] && arch=aarch64

# The toolchain comes from rust-toolchain.toml.
cargo build --locked --release

out=target/release/bundle
app="$out/onlydiffs.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/onlydiffs "$app/Contents/MacOS/onlydiffs"
cp assets/icon.icns "$app/Contents/Resources/icon.icns"
cp assets/THEME-LICENSES "$app/Contents/Resources/THEME-LICENSES"

triples="x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin x86_64-apple-darwin"
mkdir -p "$app/Contents/Resources/agents"
for triple in $triples; do
  agent="agents/onlydiffs-agent-$triple"
  if [ -x "$agent" ]; then
    cp "$agent" "$app/Contents/Resources/agents/"
  elif [ -n "${ONLYDIFFS_REQUIRE_AGENTS:-}" ]; then
    echo "no agent for $triple: run scripts/build-agents.sh first" >&2
    exit 1
  else
    echo "warning: no agent for $triple; SSH hosts on it won't connect" >&2
  fi
done

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>onlydiffs</string>
  <key>CFBundleDisplayName</key><string>onlydiffs</string>
  <key>CFBundleExecutable</key><string>onlydiffs</string>
  <key>CFBundleIdentifier</key><string>dev.hosenur.onlydiffs</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# An ad-hoc seal over the whole bundle. It proves nothing about who built it
# (the minisign signature does that) but the updater's `codesign --verify`
# catches a damaged copy with it.
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

reported=$("$app/Contents/MacOS/onlydiffs" --version)
[ "$reported" = "$version" ] || { echo "the bundle reports $reported, Cargo.toml says $version" >&2; exit 1; }

archive="$out/onlydiffs-$arch.app.tar.gz"
rm -f "$archive" "$archive.sig"
tar -czf "$archive" -C "$out" onlydiffs.app

if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  bunx --package @tauri-apps/cli@2.11.4 tauri signer sign "$here/$archive"
  test -s "$archive.sig"
fi

echo "$app"
echo "$archive"
[ -f "$archive.sig" ] && echo "$archive.sig" || echo "(unsigned: set TAURI_SIGNING_PRIVATE_KEY to sign)"
