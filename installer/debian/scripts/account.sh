# The account goes with the last thing that belongs to it, whichever package is purged last:
# files left behind would otherwise fall to the next account that gets its number.
remove_account_when_last() {
    for folder in /etc/blickholm-vms /var/lib/blickholm-vms /var/log/blickholm-vms /run/blickholm-vms; do
        [ ! -d "$folder" ] || rmdir --ignore-fail-on-non-empty "$folder" || true
    done
    # The shared package is still installed, or a removed service still has its data.
    [ ! -e /usr/lib/blickholm-vms/bh-setup ] || return 0
    [ ! -d /etc/blickholm-vms ] && [ ! -d /var/lib/blickholm-vms ] &&
        [ ! -d /var/log/blickholm-vms ] || return 0
    # userdel and groupdel, because the package adduser may already be gone when this runs.
    if getent passwd blickholm-vms >/dev/null; then
        userdel blickholm-vms || echo "The user blickholm-vms could not be removed: see above." >&2
    fi
    if getent group blickholm >/dev/null; then
        groupdel blickholm || echo "The group blickholm could not be removed: see above." >&2
    fi
}
