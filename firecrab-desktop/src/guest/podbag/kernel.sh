set -eu
export LC_ALL=C
umask 077
bb=/etc/firecrab/busybox
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir lower upper work merged
if mount -t overlay overlay -o lowerdir=lower,upperdir=upper,workdir=work merged 2>/dev/null; then
    umount merged || { trap - EXIT; exit 1; }
else
    echo overlay
fi
if [ -r /proc/config.gz ] && "$bb" zcat /proc/config.gz >config; then
    # An OCI rootfs may have none of the modules listed by the kernel.
    modules=/lib/modules/$(uname -r)
    if [ -d "$modules" ]; then
        find "$modules" -name '*.ko*' -type f >available || :
    fi
    has() {
        grep -qx "CONFIG_$1=y" config || [ -d "/sys/module/$2" ] ||
            { [ -f available ] && grep -qx "CONFIG_$1=m" config &&
              grep -Eq "/$2[.]ko([.](xz|gz|zst))?$" available; }
    }
    has BRIDGE bridge || echo bridge
    has VETH veth || echo veth
    for part in NF_TABLES NF_NAT NF_CONNTRACK NFT_NAT NFT_MASQ NFT_CT; do
        has "$part" "$(echo "$part" | tr A-Z a-z)" || { echo nftables; break; }
    done
fi
# Use Firecrab's BusyBox as the root filesystem. No pull or extra guest packages.
mkdir -p root/bin
cp "$bb" root/bin/busybox
if ! podbag run --rm --rootfs "$work/root" /bin/busybox true >trial 2>&1; then
    if grep -qi overlay trial; then echo overlay
    elif grep -qi 'create bridge' trial; then echo bridge
    elif grep -qi veth trial; then echo veth
    elif grep -Eqi 'masquerade|nftables|netlink' trial; then echo nftables
    else cat trial >&2; exit 1
    fi
fi
