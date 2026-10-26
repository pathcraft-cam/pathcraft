#!/usr/bin/env bash
# Installs the pinned Rust toolchain, the tools the AGENTS.md checklist needs, and the GitHub CLI.
# Shared by both dev container configurations.
set -euo pipefail

cd "$(dirname "$0")/.."

# The cargo registry is a named volume (devcontainer.json), which Docker creates root-owned.
sudo chown "$(id -un)":rustlang /usr/local/cargo/registry

# Installs the channel, components and targets from rust-toolchain.toml.
rustup toolchain install --no-self-update

CARGO_DENY_VERSION=0.20.2
WASMTIME_VERSION=49.0.4
GH_VERSION=2.101.0

arch="$(uname -m)"
case "$arch" in
  x86_64)
    cargo_deny_sha256=9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f
    wasmtime_sha256=6561abd54bdf941b6519cce883e0857cc9bce94d92c65287ed838d895a27f5a9
    gh_arch=amd64
    gh_sha256=9bca2d1c16825f109907a23307628a2f0698fbf99662b73a5cf0b020293072b8
    ;;
  aarch64)
    cargo_deny_sha256=995c82be0defc7a025cae49a2aa2644ce8245c9a3318fc4103907c6a285e8c7d
    wasmtime_sha256=9c1a6298dfb0df3b1249b531375dfb9d0d3eb0f1e1959982e3bc767251eb705d
    gh_arch=arm64
    gh_sha256=b57e8063f18862647c9d22727c32e9da1b963f8bf9db648fe123a6975695640f
    ;;
  *)
    echo "post-create: no pinned cargo-deny/wasmtime/gh binaries for $arch" >&2
    exit 1
    ;;
esac

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# fetch <url> <sha256> <file>: download and verify against the pinned checksum.
fetch() {
  curl -sSfL "$1" -o "$tmp/$3"
  echo "$2  $tmp/$3" | sha256sum -c --quiet -
}

f="cargo-deny-$CARGO_DENY_VERSION-$arch-unknown-linux-musl"
fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/$CARGO_DENY_VERSION/$f.tar.gz" \
  "$cargo_deny_sha256" "$f.tar.gz"
tar -xzf "$tmp/$f.tar.gz" -C "$tmp"
sudo install -m 755 "$tmp/$f/cargo-deny" /usr/local/bin/cargo-deny

f="wasmtime-v$WASMTIME_VERSION-$arch-linux"
fetch "https://github.com/bytecodealliance/wasmtime/releases/download/v$WASMTIME_VERSION/$f.tar.xz" \
  "$wasmtime_sha256" "$f.tar.xz"
tar -xJf "$tmp/$f.tar.xz" -C "$tmp"
sudo install -m 755 "$tmp/$f/wasmtime" /usr/local/bin/wasmtime

# GitHub CLI: owner questions and oracle issues live in the repository's issue tracker.
f="gh_${GH_VERSION}_linux_$gh_arch"
fetch "https://github.com/cli/cli/releases/download/v$GH_VERSION/$f.tar.gz" "$gh_sha256" "$f.tar.gz"
tar -xzf "$tmp/$f.tar.gz" -C "$tmp"
sudo install -m 755 "$tmp/$f/bin/gh" /usr/local/bin/gh

rustc --version
cargo --version
cargo deny --version
wasmtime --version
gh --version
