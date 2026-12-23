#!/usr/bin/env bash
# Builds the FFmpeg libraries that are shipped with the product, for Linux and for Windows; README.md beside it says
# what comes out. Needs Docker and curl.
#
#   bash tools/ffmpeg/build.sh [output folder]        (default: installer/out/ffmpeg)
#
# Both are built in one container of ubuntu:22.04, the oldest system the product runs on: what is built there also
# starts on every newer one. The script starts itself again inside of it.
set -euo pipefail

# A new version: both lines, and the numbers in "files" below when a major version changes (bh-decode looks for these
# names). The archive's signature was checked by hand with FFmpeg's release key
# FCF9 86EA 15E6 E293 A564 4F10 B432 2F04 D676 58D8 before its sum was written here.
version=7.1.6
sha256=d1406dea139dba8b99409d78222272fe25fe30cc5dad7e11c70874f45e4ed17f
archive=ffmpeg-$version.tar.xz
address=https://ffmpeg.org/releases/$archive

# The one place of the configure flags. No --enable-gpl, --enable-version3 or --enable-nonfree: LGPL 2.1 or later.
# The three decoders need no parser and no bitstream filter: bh-decode hands over whole frames.
flags=(
  --disable-everything --enable-decoder=h264,hevc,mjpeg
  --disable-autodetect --disable-network --disable-programs --disable-doc --disable-debug
  --disable-avformat --disable-avdevice --disable-avfilter --disable-swresample --disable-postproc
  --enable-shared --disable-static
)
# The compiler's own library goes into the DLLs, and with the "win32" compiler no winpthread is needed.
windows_flags=(
  --target-os=mingw32 --arch=x86_64 --cross-prefix=x86_64-w64-mingw32- --extra-ldflags=-static-libgcc
)

stop() {
  echo "build.sh: $*" >&2
  exit 1
}

# ---- Inside the container ----------------------------------------------------------------------------------------

# only <file> <allowed> <what it needs, one name a line>: nothing may be needed that is not shipped or of the system.
only() {
  local unknown
  echo "$1 needs:" $3
  [ -n "$3" ] || stop "it could not be read what $1 needs."
  unknown=$(grep -Eivx "$2" <<<"$3" || true)
  [ -z "$unknown" ] || stop "$1 needs something that is neither ours nor of the system:" $unknown
}

check_linux() { # file
  local dynamic name
  dynamic=$(readelf -dW "$1")
  name=$(sed -n 's/.*(SONAME).*\[\(.*\)\]/\1/p' <<<"$dynamic")
  [ "$name" = "$(basename "$1")" ] || stop "$1 calls itself '$name'."
  only "$1" '(libavutil|libswscale|libavcodec)\.so\.[0-9]+|lib(c|m|pthread|dl)\.so\.[0-9]|ld-linux-x86-64\.so\.2' \
    "$(sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' <<<"$dynamic")"
  echo "  C library: $(grep -aoE 'GLIBC_2\.[0-9]+' "$1" | sort -uV | tail -n 1)"
}

check_windows() { # file
  only "$1" '(avutil|swscale|avcodec)-[0-9]+\.dll|(kernel32|user32|bcrypt|msvcrt)\.dll' \
    "$(x86_64-w64-mingw32-objdump -p "$1" | sed -n 's/.*DLL Name: *\([^ ]*\).*/\1/p')"
}

# build <linux|windows> <folder of the libraries when installed> <files> <flag ...>
build() {
  local system=$1 from=$2 files=$3 file target=/out/$1-x64
  shift 3
  echo "==== $system"
  mkdir "/tmp/$system"
  cd "/tmp/$system"
  "/tmp/ffmpeg-$version/configure" "$@" || { tail -n 40 ffbuild/config.log >&2; stop "configure failed."; }
  grep -qF '#define FFMPEG_LICENSE "LGPL version 2.1 or later"' config.h || stop "the licence is not the LGPL 2.1."
  make -j"$(nproc)"
  make install DESTDIR="/tmp/$system/installed"

  rm -rf "$target"
  mkdir "$target"
  for file in $files; do
    # Without links: the file itself has the name that is looked for.
    install -m 0644 "installed/usr/local/$from/$file" "$target/$file"
    "check_$system" "$target/$file"
  done
  install -m 0644 "/tmp/ffmpeg-$version/COPYING.LGPLv2.1" "/tmp/ffmpeg-$version/LICENSE.md" "$target/"
  cat >"$target/SOURCE.txt" <<EOF
These libraries are FFmpeg $version (https://ffmpeg.org), unchanged, under the GNU Lesser General Public
License 2.1 or later: COPYING.LGPLv2.1. You may replace them by your own build of the same major versions.

Source archive:  $archive
SHA-256:         $sha256
From:            $address
Also kept with:  every release of Blickholm VMS, https://github.com/Cacsjep/blickholm-vms/releases
Built by:        tools/ffmpeg/build.sh of the same repository, on Ubuntu 22.04
Configured with: ./configure $*
EOF
}

if [ "${1:-}" = --inside ]; then
  tar -xf "/out/source/$archive" -C /tmp --no-same-owner
  build linux lib 'libavutil.so.59 libswscale.so.8 libavcodec.so.61' "${flags[@]}"
  build windows bin 'avutil-59.dll swscale-8.dll avcodec-61.dll' "${flags[@]}" "${windows_flags[@]}"
  exit 0
fi

# ---- Outside -----------------------------------------------------------------------------------------------------

here=$(cd "$(dirname "$0")" && pwd)
output=${1:-$here/../../installer/out/ffmpeg}
mkdir -p "$output/source"
output=$(cd "$output" && pwd)

if [ ! -f "$output/source/$archive" ]; then
  curl --fail --silent --show-error --location --proto '=https' --retry 3 --max-time 600 \
    --output "$output/source/$archive.part" "$address"
  mv "$output/source/$archive.part" "$output/source/$archive"
fi
found=$(sha256sum <"$output/source/$archive")
found=${found%% *}
[ "$found" = "$sha256" ] ||
  stop "$output/source/$archive has the SHA-256 $found and not $sha256. Nothing was built. Delete it and look at where it came from."

image=bh-build-ffmpeg
docker build --tag "$image" - <<'EOF'
FROM ubuntu:22.04
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      gcc libc6-dev make nasm xz-utils gcc-mingw-w64-x86-64-win32 \
 && rm -rf /var/lib/apt/lists/*
EOF
docker run --rm --init --network none --user "$(id -u):$(id -g)" --env HOME=/tmp \
  --volume "$here:/tool:ro" --volume "$output:/out" "$image" bash /tool/build.sh --inside

echo "The libraries are in $output."
