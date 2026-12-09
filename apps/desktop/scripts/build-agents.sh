#!/usr/bin/env bash
# Builds the agent the app uploads to SSH hosts, one per platform it supports,
# into apps/desktop/agents/, where scripts/bundle.sh puts them in the bundle:
#
#   agents/onlydiffs-agent-<triple>
#
# Linux targets go through `cargo-zigbuild` (needs `zig`), which pins the
# glibc version: built against the runner's glibc, the agent would refuse to
# start on any host older than the runner, which is most build servers. 2.17 is
# CentOS 7. Not musl: the agent is also the Claude channel on a host and
# resolves the user's home through NSS, as every other program there does.
#
# With arguments, builds only those triples: `build-agents.sh aarch64-apple-darwin`.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
crates="$here/../../crates"
out="$here/agents"
mkdir -p "$out"

GLIBC="${ONLYDIFFS_AGENT_GLIBC:-2.17}"

# The app checks the agent on a host by running it with --version, and accepts it
# only when it prints the app's own version.
app=$(awk -F'"' '/^version = /{print $2; exit}' "$here/Cargo.toml")
agent=$(awk -F'"' '/^version = /{print $2; exit}' "$crates/agent/Cargo.toml")
if [ "$app" != "$agent" ]; then
  echo "crates/agent/Cargo.toml is $agent but the app is $app; set them the same." >&2
  exit 1
fi

build() {
  local triple="$1"
  echo "--- agent for $triple"
  case "$triple" in
    *-linux-gnu)
      cargo zigbuild --manifest-path "$crates/Cargo.toml" -p onlydiffs-agent \
        --release --locked --target "$triple.$GLIBC" ;;
    *)
      cargo build --manifest-path "$crates/Cargo.toml" -p onlydiffs-agent \
        --release --locked --target "$triple" ;;
  esac
  cp "$crates/target/$triple/release/onlydiffs-agent" "$out/onlydiffs-agent-$triple"
  chmod 755 "$out/onlydiffs-agent-$triple"
}

# The hosts people have. A platform missing here is refused politely when the
# app probes the host, rather than guessed at.
triples=("$@")
[ ${#triples[@]} -gt 0 ] || triples=(
  x86_64-unknown-linux-gnu
  aarch64-unknown-linux-gnu
  aarch64-apple-darwin
  x86_64-apple-darwin
)
for triple in "${triples[@]}"; do
  build "$triple"
done

ls -la "$out"
