#!/bin/sh
# Tries the packages in fresh containers: install, update, change of role, remove, purge, leftovers.
# What happens inside is in test-inside.sh.
#
#   sh test.sh <folder with the packages> [image ...]        (default: debian:12 ubuntu:24.04)
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
[ $# -ge 1 ] && [ -d "$1" ] || { echo "test.sh: name the folder with the packages." >&2; exit 1; }
packages=$(CDPATH='' cd -- "$1" && pwd)
shift
[ $# -gt 0 ] || set -- debian:12 ubuntu:24.04
command -v docker >/dev/null || { echo "test.sh: docker is missing on this computer." >&2; exit 1; }

# Git Bash on Windows would change the paths that are meant for the container.
export MSYS_NO_PATHCONV=1

container=bh-packages-test-$$
clean() {
    timeout 60 docker rm -f -v "$container" >/dev/null 2>&1 || true
}
trap clean EXIT
trap 'exit 1' HUP INT TERM

result=0
for image in "$@"; do
    echo "==== $image"
    clean
    if timeout 300 docker run -d --name "$container" "$image" sleep 3000 >/dev/null &&
        (cd "$packages" && timeout 120 docker cp . "$container:/packages") &&
        (cd "$here" && timeout 60 docker cp test-inside.sh "$container:/test-inside.sh") &&
        timeout 2400 docker exec "$container" bash /test-inside.sh; then
        echo "==== $image: passed"
    else
        echo "==== $image: FAILED"
        result=1
    fi
done
exit $result
