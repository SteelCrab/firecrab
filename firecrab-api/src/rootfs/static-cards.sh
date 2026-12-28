
if [ -s /etc/firecrab/static-cards ]; then
  card_ip() {
    if [ -x /etc/firecrab/busybox ]; then
      /etc/firecrab/busybox ip "$@"
    else
      ip "$@"
    fi
  }
  card_address() {
    card_ip addr add "$1" dev "$2" 2>/dev/null && return 0
    case "$(card_ip addr show dev "$2")" in
      *" $1 "*) return 0 ;;
      *) return 1 ;;
    esac
  }
  card_up() {
    for link in /sys/class/net/*; do
      [ -r "$link/address" ] || continue
      read -r actual < "$link/address" || continue
      [ "$actual" = "$1" ] || continue
      dev=${link##*/}
      [ "$dev" != eth0 ] || return 1
      v6=/proc/sys/net/ipv6/conf/$dev
      if [ -d "$v6" ]; then
        echo 0 > "$v6/accept_ra_defrtr" || return 1
        echo 0 > "$v6/accept_ra" || return 1
        echo 0 > "$v6/addr_gen_mode" || return 1
        echo 0 > "$v6/use_tempaddr" || return 1
        if [ "$3" != - ]; then
          echo 0 > "$v6/disable_ipv6" || return 1
        fi
      fi
      card_address "$2" "$dev" || return 1
      card_ip link set dev "$dev" up || return 1
      [ "$3" = - ] || card_address "$3" "$dev" || return 1
      return 0
    done
    return 1
  }
  while read -r mac addr addr6; do
    if ! card_up "$mac" "$addr" "$addr6"; then
      echo "FIRECRAB_NETWORK_FAILED static-card" >/dev/console
      exit 1
    fi
  done < /etc/firecrab/static-cards
fi
