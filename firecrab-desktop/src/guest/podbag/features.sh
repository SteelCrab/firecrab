export LC_ALL=C
bb=/etc/firecrab/busybox
release=$(uname -r)
if [ -r /proc/config.gz ]; then
    config=$("$bb" zcat /proc/config.gz) || exit 1
elif [ -r "/boot/config-$release" ]; then
    config=$(cat "/boot/config-$release") || exit 1
else
    exit 0
fi
has() {
    [ -d "/sys/module/$2" ] && return 0
    case "
$config
" in
        *"
CONFIG_$1=y
"*) return 0 ;;
        *"
CONFIG_$1=m
"*) find "/lib/modules/$release" -name "$2.ko*" -type f 2>/dev/null |
            grep -Eq "/$2[.]ko([.](xz|gz|zst))?$" && return 0 ;;
    esac
    return 1
}
has OVERLAY_FS overlay || echo overlay
has BRIDGE bridge || echo bridge
has VETH veth || echo veth
for part in NF_TABLES NF_NAT NF_CONNTRACK NFT_NAT NFT_MASQ NFT_CT; do
    has "$part" "$(echo "$part" | tr A-Z a-z)" || { echo nftables; break; }
done
