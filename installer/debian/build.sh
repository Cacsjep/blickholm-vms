#!/bin/sh
# Builds the packages for Debian and Ubuntu with dpkg-deb; README.md beside it says what is in them.
#
#   sh build.sh --version 0.1.0 --binaries target/release --output dist [--arch amd64]
#
# The maintainer's address is not in the repository: BH_MAINTAINER="Blickholm <address>".
set -eu
umask 022

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH='' cd -- "$here/../.." && pwd)
programs='bh-management bh-recording bh-worker bh-tray bh-ctl bh-setup'
maintainer=${BH_MAINTAINER:-Blickholm <packages@blickholm.example>}
libraries='libavutil.so.59 libswscale.so.8 libavcodec.so.61'
licences='COPYING.LGPLv2.1 LICENSE.md SOURCE.txt'
version='' binaries='' output='' arch=amd64

stop() {
    echo "build.sh: $*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || stop "$1 needs a value, or is not known: see the head of this file."
    case "$1" in
        --version) version=$2 ;;
        --binaries) binaries=$2 ;;
        --output) output=$2 ;;
        --arch) arch=$2 ;;
        *) stop "$1 is not known: see the head of this file." ;;
    esac
    shift 2
done

# ---- What must be there ----------------------------------------------------------------------

[ -n "$version" ] || stop "--version is missing: the one of the workspace in Cargo.toml."
[ -n "$binaries" ] || stop "--binaries is missing: the folder of the release programs."
[ -n "$output" ] || stop "--output is missing: the folder for the packages."
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' ||
    stop "the version '$version' does not look like 1.2.3 or 1.2.3-beta.1."
# "~" sorts before the release, "-" would sort after it.
deb_version=$(printf '%s' "$version" | tr '-' '~')

# The machine of an ELF file: two bytes at offset 18.
case "$arch" in
    amd64) machine=3e00 ffmpeg=linux-x64 ;;
    arm64) machine=b700 ffmpeg=linux-arm64 ;;
    *) stop "the architecture '$arch' is not known: amd64 or arm64." ;;
esac

for tool in dpkg-deb dpkg gzip md5sum od sed; do
    command -v "$tool" >/dev/null || stop "the program $tool is missing on this computer."
done
[ -d "$binaries" ] || stop "the folder $binaries does not exist: run cargo build --release first."
missing=''
for program in $programs; do
    [ -f "$binaries/$program" ] || missing="$missing $program"
done
[ -z "$missing" ] ||
    stop "$binaries has no:$missing. Run cargo build --release --workspace --exclude bh-sim-device --locked."
for program in $programs; do
    found=$(od -An -tx1 -j18 -N2 "$binaries/$program" | tr -d ' \n')
    [ "$found" = "$machine" ] || stop "$binaries/$program is not a Linux program for $arch."
done
ffmpeg=$root/installer/out/ffmpeg/$ffmpeg
[ -d "$ffmpeg" ] || stop "$ffmpeg is missing: run bash tools/ffmpeg/build.sh first."
for file in $libraries $licences; do
    [ -f "$ffmpeg/$file" ] || stop "$ffmpeg has no $file: run bash tools/ffmpeg/build.sh again."
done
for file in $libraries; do
    found=$(od -An -tx1 -j18 -N2 "$ffmpeg/$file" | tr -d ' \n')
    [ "$found" = "$machine" ] || stop "$ffmpeg/$file is not a Linux library for $arch."
done
for file in LICENSE.md web/app/index.html web/tray/index.html web/brand/favicon.svg; do
    [ -f "$root/$file" ] || stop "$root/$file is missing."
done
# Programs of an older build would otherwise be packed under a new number.
if [ "$(dpkg --print-architecture)" = "$arch" ]; then
    says=$("$binaries/bh-ctl" --version) || stop "$binaries/bh-ctl does not run here."
    [ "$says" = "bh-ctl $version" ] ||
        stop "the programs are of another version: '$says', and --version is $version."
fi

mkdir -p "$output"
output=$(CDPATH='' cd -- "$output" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

# dpkg-deb takes the times of the files in the package from it.
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(date +%s)}
export SOURCE_DATE_EPOCH

# ---- Helpers ---------------------------------------------------------------------------------

# The oldest C library with which these programs start. apt then refuses an older system with a
# reason, instead of a service that does not start.
libc_of() {
    needed=$(cd "$binaries" && grep -aoEh 'GLIBC_2\.[0-9]+(\.[0-9]+)?' "$@" | sed 's/GLIBC_//' |
        sort -uV | tail -n 1)
    [ -n "$needed" ] || stop "no version of the C library found in: $*."
    printf 'libc6 (>= %s)' "$needed"
}

# fill <template> <file> <mode>: writes a template with the values of the package being made.
fill() {
    sed -e "/^@ACCOUNT@\$/{
r $here/scripts/account.sh
d
}" "$1" | sed \
        -e "s|@PACKAGE@|$package|g" \
        -e "s|@SERVICE@|$service|g" \
        -e "s|@ROLE@|$role|g" \
        -e "s|@TITLE@|$title|g" \
        -e "s|@VERSION@|$deb_version|g" \
        -e "s|@ARCH@|$arch|g" \
        -e "s|@LIBC@|$libc|g" \
        -e "s|@SIZE@|$size|g" \
        -e "s|@MAINTAINER@|$maintainer|g" >"$2"
    chmod "$3" "$2"
    if grep -Eq '@[A-Z]+@' "$2"; then stop "$1 has a value that build.sh does not know."; fi
}

# begin <short name> <service> <role> <title>
begin() {
    short=$1 package=blickholm-vms-$1 service=$2 role=$3 title=$4 libc='' size=''
    tree=$work/$package
    lib=$tree/usr/lib/blickholm-vms
    share=$tree/usr/share
    doc=$share/doc/$package
    mkdir -p "$tree/DEBIAN" "$lib" "$doc"
    install -m 0644 "$root/LICENSE.md" "$doc/copyright"
    {
        echo "$package ($deb_version) stable; urgency=medium"
        echo
        echo "  * Version $version. What changed is in the notes of the release."
        echo
        echo " -- $maintainer  $(LC_ALL=C date -u -R -d "@$SOURCE_DATE_EPOCH")"
    } | gzip -9n >"$doc/changelog.gz"
    chmod 0644 "$doc/changelog.gz"
}

finish() {
    size=$(du -sk --exclude=DEBIAN "$tree" | cut -f1)
    fill "$here/control/$short" "$tree/DEBIAN/control" 0644
    (cd "$tree" && find usr -type f -print0 | sort -z | xargs -0 md5sum) >"$tree/DEBIAN/md5sums"
    chmod 0644 "$tree/DEBIAN/md5sums"
    # xz, because the zstd that Ubuntu takes by itself is not read by every dpkg.
    dpkg-deb --root-owner-group -Zxz --build "$tree" \
        "$output/${package}_${deb_version}_$arch.deb"
}

# ---- The packages ----------------------------------------------------------------------------

make_common() {
    begin common '' '' ''
    for program in bh-tray bh-ctl bh-setup; do
        install -m 0755 "$binaries/$program" "$lib/$program"
    done
    libc=$(libc_of bh-tray bh-ctl bh-setup)
    mkdir -p "$tree/usr/bin" "$share/blickholm-vms" "$share/icons/hicolor/scalable/apps"
    ln -s ../lib/blickholm-vms/bh-ctl "$tree/usr/bin/bh-ctl"
    # The programs look for "web" beside themselves; data belongs in /usr/share.
    cp -R "$root/web" "$share/blickholm-vms/web"
    find "$share/blickholm-vms/web" -type d -exec chmod 0755 {} +
    find "$share/blickholm-vms/web" -type f -exec chmod 0644 {} +
    ln -s ../../share/blickholm-vms/web "$lib/web"
    # The mark on black: the white one alone is not seen on a light desktop.
    install -m 0644 "$root/web/brand/favicon.svg" \
        "$share/icons/hicolor/scalable/apps/blickholm-vms.svg"
    fill "$here/scripts/common.postinst" "$tree/DEBIAN/postinst" 0755
    fill "$here/scripts/common.postrm" "$tree/DEBIAN/postrm" 0755
    finish
}

# make_service <short name> <service> <role> <title>
make_service() {
    begin "$@"
    install -m 0755 "$binaries/bh-$service" "$lib/bh-$service"
    set -- "bh-$service"
    if [ "$service" = recording ]; then
        # The recording server starts bh-worker from its own folder, and that looks for our FFmpeg
        # in the folder beside itself.
        install -m 0755 "$binaries/bh-worker" "$lib/bh-worker"
        set -- "$@" bh-worker
        mkdir -p "$lib/ffmpeg" "$doc/ffmpeg"
        for file in $libraries; do
            install -m 0644 "$ffmpeg/$file" "$lib/ffmpeg/$file"
            set -- "$@" "$ffmpeg/$file"
        done
        for file in $licences; do
            install -m 0644 "$ffmpeg/$file" "$doc/ffmpeg/$file"
        done
    fi
    libc=$(libc_of "$@")
    # /etc/xdg/autostart is empty here: postinst puts a link into it, and dpkg takes the folder away.
    mkdir -p "$tree/usr/lib/systemd/system" "$share/applications" "$tree/etc/xdg/autostart"
    fill "$here/service.unit" "$tree/usr/lib/systemd/system/blickholm-$service.service" 0644
    install -m 0644 "$here/desktop/$short.desktop" "$share/applications/$package.desktop"
    for script in postinst prerm postrm; do
        fill "$here/scripts/service.$script" "$tree/DEBIAN/$script" 0755
    done
    finish
}

make_common
make_service management management '' 'Management Server'
make_service recording recording active 'Recording Server'
make_service failover recording failover 'Failover Server'

# ---- SIGNING GOES HERE -----------------------------------------------------------------------
# Not done yet. apt checks the signature of a repository (InRelease), not of a single .deb; a
# single file gets a detached signature over the list of checksums of $output.
# ----------------------------------------------------------------------------------------------

echo "The packages are in $output."
