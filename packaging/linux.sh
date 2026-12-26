#!/usr/bin/env bash
# Builds the .deb, .rpm and .tar.gz into dist/.
# Meant to run as root inside an almalinux:9 container: its older glibc (2.34)
# keeps the binary compatible with Ubuntu 22.04+, Debian 12+, Fedora and RHEL 9+.
#
#   podman run --rm -v "$PWD:/src:Z" -w /src almalinux:9 packaging/linux.sh
set -euo pipefail
cd "$(dirname "$0")/.."

dnf install -y -q --allowerasing curl
dnf install -y -q --enablerepo=crb gcc gcc-c++ cmake make perl-core pkgconf-pkg-config tar gzip rpm-build \
  libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel \
  libXi-devel mesa-libGL-devel

if ! command -v cargo >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
  export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
fi
cargo install --locked cargo-deb@3.8.0 cargo-generate-rpm@0.21.1

cargo test --release --locked
cargo build --release --locked

arch=$(uname -m)
name="any-browser-linux-$arch"
rm -rf dist
mkdir -p "dist/$name"

cargo deb --no-build --no-strip --output "dist/$name.deb"
cargo generate-rpm --output "dist/$name.rpm"

install -m755 target/release/any-browser "dist/$name/"
install -m644 assets/any-browser.desktop LICENSE assets/fonts/Inter-OFL.txt "dist/$name/"
install -m644 assets/icons/icon-256.png "dist/$name/any-browser.png"
tar -C dist -czf "dist/$name.tar.gz" "$name"
rm -r "dist/$name"
ls -lh dist
