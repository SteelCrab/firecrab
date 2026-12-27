# Prepares the account that `firecrab shell` logs in to.
# Runs as root in the sandbox: sh -s -- check|create <wanted name> [probe]
# Prints one word, or `ready <name>`. A non-zero exit means the work failed.
set -eu
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin; export PATH
umask 022
version=1
action=$1
wanted=$2
probe=${3:-}
state=/var/lib/firecrab/shell-account

value() { sed -n "s/^$1=//p" "$state" 2>/dev/null | head -n 1; }
save() { printf '%s\n' "$@" > "$state.tmp"; mv "$state.tmp" "$state"; sync "$state"; }
exists() { id -u -- "$1" >/dev/null 2>&1; }
prepared() { [ "$(value version)" = "$version" ] && exists "$(value user)"; }
ready() {
  echo "ready $(value user)"
  [ -n "$probe" ] || exit 0
  # The same name as the boot check, so that a private network counts as online.
  name=$(cat /etc/firecrab/dns-probe 2>/dev/null || echo example.com)
  timeout 2 getent ahostsv4 "$name" >/dev/null 2>&1 || echo offline
  exit 0
}

[ ! -e /run/firecrab/stopping ] || { echo stopping; exit 0; }
# Before `outdated`: a restart would not help a sandbox that can never work.
prepared || command -v apt-get >/dev/null 2>&1 || { echo unsupported; exit 0; }
[ -s /etc/firecrab/guest-files ] || { echo outdated; exit 0; }
! prepared || ready
[ "$action" = create ] || { echo missing; exit 0; }

mkdir -p /var/lib/firecrab /run/firecrab
exec 9>/run/firecrab/shell-account.lock
flock 9
! prepared || ready

missing=
for tool in bash sudo git less; do
  command -v "$tool" >/dev/null 2>&1 || missing="$missing $tool"
done
if [ -n "$missing" ]; then
  export DEBIAN_FRONTEND=noninteractive LC_ALL=C
  # The first boot may still be installing packages.
  tries=0
  until output=$(dpkg --configure -a 2>&1); do
    # Missing dependencies fail it too: `--fix-broken` below repairs that.
    case $output in *'locked by another process'*) ;; *) break ;; esac
    tries=$((tries + 1))
    [ "$tries" -lt 60 ] || { echo "$output" >&2; exit 1; }
    sleep 5
  done
  options="-o DPkg::Lock::Timeout=300 -o Acquire::ForceIPv4=true -o Acquire::Retries=3 -o Acquire::http::Timeout=10 -o Acquire::https::Timeout=10 -o Acquire::Languages=none"
  # shellcheck disable=SC2086 # both are lists of words.
  install() { apt-get install -y -qq --fix-broken --no-install-recommends $options $missing </dev/null >&2; }
  # The first boot has just fetched the package lists, so try them first.
  # shellcheck disable=SC2086
  install 2>/dev/null || {
    timeout 600 apt-get update -qq -o APT::Update::Error-Mode=any $options </dev/null >&2 && install
  } || { echo no-packages; exit 0; }
fi

# Disks without the Firecrab boot script do not name the VM themselves, and sudo looks the name up.
name=$(hostname)
grep -qwF -- "$name" /etc/hosts 2>/dev/null || printf '127.0.1.1\t%s\n' "$name" >> /etc/hosts

# The name is saved before the account exists: a run that was cut short finishes the same account.
user=$(value user)
if [ -z "$user" ]; then
  for user in "$wanted" dev ''; do
    [ -n "$user" ] || { echo no-name; exit 0; }
    getent passwd "$user" >/dev/null || getent group "$user" >/dev/null || break
  done
  save "user=$user"
elif [ -z "$(value version)" ] && exists "$user" && [ ! -d "/home/$user" ]; then
  userdel -- "$user"
fi
if ! exists "$user"; then
  useradd -m -U -s /bin/bash -- "$user"
  # The VM's own host name is an opaque id; the prompt shows the sandbox name.
  # shellcheck disable=SC2016 # .bashrc expands it.
  sed -i '/PS1=/s/\\h/${FIRECRAB_SANDBOX:-\\h}/g' "/home/$user/.bashrc" 2>/dev/null || :
fi
# `useradd` leaves `!`, which sshd treats as a locked account. `*` only means "no password".
usermod -p '*' -- "$user"
# An image import drops set-user-ID bits, so a sudo that came with the image has none.
chmod u+s "$(command -v sudo)"
rule=/etc/sudoers.d/firecrab-shell
printf '%s ALL=(ALL:ALL) NOPASSWD:ALL\n' "$user" > "$rule.tmp"
chmod 0440 "$rule.tmp"
visudo -cqf "$rule.tmp" >&2
mv "$rule.tmp" "$rule"
save "version=$version" "user=$user"
ready
