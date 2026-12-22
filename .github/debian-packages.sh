#!/usr/bin/env bash
# Builds the Linux release programs and the Debian packages in a container of ubuntu:22.04, for ci.yml and
# release.yml. It is the oldest system the programs shall run on: built on a newer one, they need its C library and
# do not start there or on Debian 12. The runner may be any newer Ubuntu.
#
#   bash .github/debian-packages.sh <folder in the repository for the packages>
#
# The compiler is the one rustup has put on the runner, so rust-toolchain.toml alone says which. The container sees
# the repository and cargo's folder under the same paths and as the same user as outside, so the caches of the
# workflow hold for it. BH_MAINTAINER is handed on to installer/debian/build.sh.
set -euo pipefail

output=$1
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
sysroot=$(rustc --print sysroot)
cargo_home=${CARGO_HOME:-$HOME/.cargo}
mkdir -p "$cargo_home"
# Cargo.toml alone says the version.
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)

image=bh-build-ubuntu-22.04
# The libraries are those of crates/bh-tray, as in the job "check".
docker build --tag "$image" - <<'EOF'
FROM ubuntu:22.04
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      build-essential ca-certificates pkg-config \
      libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev libsoup-3.0-dev \
      libjavascriptcoregtk-4.1-dev libxdo-dev \
 && rm -rf /var/lib/apt/lists/*
EOF

docker run --rm --init --user "$(id -u):$(id -g)" \
  --volume "$root:$root" --volume "$cargo_home:$cargo_home" --volume "$sysroot:$sysroot:ro" --workdir "$root" \
  --env HOME=/tmp --env CARGO_HOME="$cargo_home" \
  --env PATH="$sysroot/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
  --env CARGO_TERM_COLOR --env CARGO_INCREMENTAL --env BH_MAINTAINER \
  "$image" bash -euo pipefail -c '
    rustc --version
    # Without the simulated camera: it would switch on the "testing" features in the programs that are shipped.
    cargo build --release --workspace --exclude bh-sim-device --locked
    sh installer/debian/build.sh --version "$1" --binaries target/release --output "$2"
  ' build "$version" "$output"
