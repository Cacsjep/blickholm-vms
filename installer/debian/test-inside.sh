#!/bin/bash
# Runs as root in a fresh container without systemd, started by test.sh. The packages are in
# /packages. It ends at the first step that fails.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive LC_ALL=C

lib=/usr/lib/blickholm-vms
management=blickholm-vms-management recording=blickholm-vms-recording
failover=blickholm-vms-failover common=blickholm-vms-common
pid=''

step() { echo "-- $*"; }
fail() {
    echo "FAILED: $*" >&2
    exit 1
}

# at_end: whatever stopped the test, also a command that failed without a word of its own, the last
# lines of each log say why. With --service the service writes to its log file only.
at_end() {
    local code=$? log
    [ -z "$pid" ] || kill -KILL "$pid" 2>/dev/null || true
    [ "$code" -ne 0 ] || return 0
    for log in /var/log/blickholm-vms/*/*.log; do
        [ -f "$log" ] || continue
        echo "---- the last lines of $log" >&2
        tail -n 80 "$log" >&2 || true
    done
}
trap at_end EXIT

# has_worker <package>: the worker and our FFmpeg are in it, and the worker loads them as the user
# of the service. It says so in its first message (bh-worker-link, wire.rs), without a camera, and
# ends with its input: 0b is the message, 01 that it can decode; otherwise the reason follows.
has_worker() {
    local file listed
    [ -x $lib/bh-worker ] || fail "$1 has no bh-worker"
    for file in libavutil.so.59 libswscale.so.8 libavcodec.so.61; do
        [ -f "$lib/ffmpeg/$file" ] || fail "$1 has no $file"
    done
    # Images leave out most of /usr/share/doc, so the list of the package is asked.
    listed=$(dpkg -L "$1")
    for file in COPYING.LGPLv2.1 LICENSE.md SOURCE.txt; do
        [[ "$listed" == *"/usr/share/doc/$1/ffmpeg/$file"* ]] || fail "$1 has no $file"
    done
    timeout 30 setpriv --reuid=blickholm-vms --regid=blickholm --clear-groups \
        $lib/bh-worker </dev/null >/tmp/hello || fail "bh-worker ended with an error"
    [ "$(od -An -tx1 -N2 /tmp/hello | tr -d ' \n')" = 0b01 ] ||
        fail "bh-worker cannot decode: $(tail -c +12 /tmp/hello)"
}
apt_get() { timeout 900 apt-get -y -q -o Dpkg::Use-Pty=0 "$@" </dev/null; }
install_ours() { apt_get install --no-install-recommends "$@"; }

# file <package>: its one file in /packages.
file() {
    local found=(/packages/"$1"_*.deb)
    [ ${#found[@]} -eq 1 ] && [ -f "${found[0]}" ] || fail "/packages must hold one file of $1"
    echo "${found[0]}"
}

databases() {
    timeout 30 runuser -u postgres -- psql -XAtc \
        "select 'database ' || datname from pg_database union select 'role ' || rolname from pg_roles order by 1"
}

# Every path that a package of ours could leave behind.
files() {
    find / -xdev \( -path /proc -o -path /sys -o -path /dev -o -path /tmp -o -path /packages \
        -o -path /var/cache -o -path /var/lib/apt -o -path /var/lib/dpkg -o -path /var/log/apt \
        -o -path /var/lib/postgresql -o -path /var/log/postgresql -o -path /run/postgresql \) -prune \
        -o -print | grep -Ev '^/etc/(passwd|group|shadow|gshadow|subuid|subgid)-$' | sort
}

# is_owned <path> <user:group> <mode>
is_owned() {
    local found
    found=$(stat -c '%U:%G %a' "$1") || fail "$1 is missing"
    [ "$found" = "$2 $3" ] || fail "$1 is $found and not $2 $3"
}

# start <service>: what the unit does, by hand.
start() {
    install -d -m 0750 -o blickholm-vms -g blickholm /run/blickholm-vms
    (umask 0027 && exec setpriv --reuid=blickholm-vms --regid=blickholm --clear-groups \
        "$lib/bh-$1" --service) &
    pid=$!
}

# ends_with <code>: the service ends in time and with this code.
ends_with() {
    local code=0
    timeout 40 tail --pid="$pid" -f /dev/null || fail "the service did not end"
    wait "$pid" || code=$?
    pid=''
    [ "$code" -eq "$1" ] || fail "the service ended with $code and not with $1"
}

stop() {
    kill -TERM "$pid"
    ends_with 0
}

# answers <service> <highest good exit code of bh-ctl status>
answers() {
    local code
    for _ in $(seq 60); do
        code=0
        timeout 10 bh-ctl "$1" status >/tmp/status 2>&1 || code=$?
        if [ "$code" -le "$2" ]; then
            cat /tmp/status
            return 0
        fi
        kill -0 "$pid" 2>/dev/null || break
        sleep 1
    done
    cat /tmp/status >&2
    fail "bh-ctl $1 status ended with $code"
}

# has_role <active|failover>: bh-ctl ends with 1 or 2 when a part is not in order. That is an answer
# too, and expected of a recording server without a management server.
has_role() {
    local code=0 answer
    answer=$(timeout 10 bh-ctl recording status --json) || code=$?
    [ "$code" -le 2 ] || fail "bh-ctl recording status --json ended with $code"
    [[ "$answer" =~ \"role\"[[:space:]]*:[[:space:]]*\"$1\" ]] ||
        fail "the role is not $1: $answer"
}

step "what our packages need, before the first look at the files"
timeout 300 apt-get -q update </dev/null
apt_get install --no-install-recommends postgresql adduser libgcc-s1
# Images forbid the start of services, so Postgres is started here.
while read -r version cluster _; do
    timeout 60 pg_ctlcluster "$version" "$cluster" start
done < <(pg_lsclusters -h)
timeout 60 bash -c 'until pg_isready -q; do sleep 1; done' || fail "Postgres did not start"
databases >/tmp/databases-before
files >/tmp/files-before

step "install the management server"
install_ours "$(file $common)" "$(file $management)"
bh-ctl --version
[ -f $lib/web/app/index.html ] || fail "the page does not lie beside the programs"
[ -L /etc/systemd/system/multi-user.target.wants/blickholm-management.service ] ||
    fail "the unit is not enabled"
[ -f /etc/xdg/autostart/$management.desktop ] || fail "the tray app does not start at sign-in"
is_owned /etc/blickholm-vms/management blickholm-vms:blickholm 700
is_owned /etc/blickholm-vms/management/settings.json blickholm-vms:blickholm 600
is_owned /var/log/blickholm-vms/management blickholm-vms:blickholm 750
databases | diff /tmp/databases-before - && fail "no database was made"

step "run it: the database is in order without a question"
start management
answers management 0
is_owned /run/blickholm-vms/management.sock blickholm-vms:blickholm 660
certificate=$(timeout 10 bh-ctl management certificate --json)

step "a restart asked for ends with the code for systemd"
timeout 10 bh-ctl management restart
ends_with 75
start management
answers management 0
stop

step "update: the same package again"
databases >/tmp/databases-installed
install_ours --reinstall "$(file $common)" "$(file $management)"
databases | diff /tmp/databases-installed - || fail "the update changed the databases"
start management
answers management 0
[ "$certificate" = "$(timeout 10 bh-ctl management certificate --json)" ] ||
    fail "the update changed the certificate"
stop

step "remove keeps the data, and it works again after a new installation"
apt_get remove $management
[ -f /etc/blickholm-vms/management/settings.json ] || fail "remove took the settings"
[ ! -e /etc/xdg/autostart/$management.desktop ] || fail "the tray app would still start"
databases | diff /tmp/databases-installed - || fail "remove touched the databases"
install_ours "$(file $management)"
start management
answers management 0
[ "$certificate" = "$(timeout 10 bh-ctl management certificate --json)" ] ||
    fail "the certificate is another one after the new installation"
stop

step "the recording server, then the failover server in its place"
install_ours "$(file $recording)"
has_worker $recording
start recording
# It has no management server yet, which its status may say.
answers recording 2
has_role active
stop
install_ours "$(file $failover)"
apt_get purge $recording
has_worker $failover
[ -f /etc/blickholm-vms/recording/settings.json ] || fail "the purge took what is in use"
start recording
answers recording 2
has_role failover
stop

step "purge"
apt_get purge $management $failover $common
result=0
if ! databases | diff /tmp/databases-before -; then
    echo "LEFT OVER (or gone) in Postgres: see above" >&2
    result=1
fi
if ! files | diff /tmp/files-before -; then
    echo "LEFT OVER (>) or gone (<): see above" >&2
    result=1
fi
for name in "passwd blickholm-vms" "group blickholm"; do
    # shellcheck disable=SC2086
    if getent $name; then
        echo "LEFT OVER: $name" >&2
        result=1
    fi
done
[ $result -eq 0 ] && step "nothing is left"
exit $result
