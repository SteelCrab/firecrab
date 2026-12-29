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
online() {
  # The same name as the boot check, so that a private network counts as online.
  name=$(cat /etc/firecrab/dns-probe 2>/dev/null || echo example.com)
  timeout 2 getent ahostsv4 "$name" >/dev/null 2>&1
}
ready() {
  echo "ready $(value user)"
  [ -z "$probe" ] || online || echo offline
  exit 0
}
stopping() { [ ! -e /run/firecrab/stopping ] || { echo stopping; exit 0; }; }
has() { command -v "$1" >/dev/null 2>&1; }
needed() {
  missing=
  for tool in useradd usermod userdel; do
    "$tool" --help >/dev/null 2>&1 || missing="$missing $tool"
  done
  getent passwd root >/dev/null 2>&1 && getent group root >/dev/null 2>&1 || missing="$missing getent"
  bash -c : >/dev/null 2>&1 || missing="$missing bash"
  sudo -V >/dev/null 2>&1 || missing="$missing sudo"
  visudo -V >/dev/null 2>&1 || missing="$missing visudo"
  # The BusyBox applet has the same name but cannot change uid or gid.
  setpriv --reuid 0 --regid 0 --clear-groups true >/dev/null 2>&1 || missing="$missing setpriv"
}

stopping
manager=
if ! prepared; then
  for tool in apt-get apk dnf dnf5 microdnf yum zypper pacman; do
    if has "$tool"; then manager=$tool; break; fi
  done
  if [ -z "$manager" ]; then
    needed
    if [ -n "$missing" ]; then
      echo "Missing:$missing" >&2
      echo unsupported
      exit 0
    fi
  fi
fi
[ -s /etc/firecrab/guest-files ] || { echo outdated; exit 0; }
! prepared || ready
[ "$action" = create ] || { echo missing; exit 0; }

mkdir -p /var/lib/firecrab /run/firecrab
exec 9>/run/firecrab/shell-account.lock
flock 9
stopping
! prepared || ready

needed
for tool in git less; do
  has "$tool" || missing="$missing $tool"
done
if [ -n "$manager" ] && [ -n "$missing" ]; then
  case $manager in
    apt-get)
      packages=
      for tool in $missing; do
        case $tool in
          useradd|usermod|userdel) case "$packages " in *' passwd '*) continue;; esac; tool=passwd ;;
          visudo) case "$packages " in *' sudo '*) continue;; esac; tool=sudo ;;
          getent) tool=libc-bin ;;
          setpriv) tool=util-linux ;;
        esac
        packages="$packages $tool"
      done ;;
    apk) packages="bash sudo shadow setpriv git less musl-utils" ;;
    zypper) packages="bash sudo shadow util-linux git-core less" ;;
    pacman) packages="bash sudo shadow util-linux git less" ;;
    *) packages="bash sudo shadow-utils util-linux git-core less" ;;
  esac
  # Bound the whole job, including retries and waiting for a first-boot lock.
  # shellcheck disable=SC2086
  set -- sh -s -- "$manager" $packages
  offline=
  if ! online; then offline=1; set -- timeout 40 "$@"; fi
  log=/run/firecrab/shell-packages
  umask 077
  trap 'rm -f "$log"' EXIT
  "$@" >"$log" 2>&1 <<'INSTALL' || :
umask 022
export LC_ALL=C
manager=$1
shift
wait_for_packages() {
  waited=0
  if [ -x /etc/firecrab/busybox ]; then set -- /etc/firecrab/busybox pidof "$@"
  else set -- pidof "$@"; fi
  while "$@" >/dev/null 2>&1; do
    [ "$waited" -lt 600 ] || { echo 'Package manager busy.' >&2; return 1; }
    sleep 2
    waited=$((waited + 2))
  done
}
case $manager in
apt-get)
  export DEBIAN_FRONTEND=noninteractive
  tries=0
  until output=$(dpkg --configure -a 2>&1); do
    # Missing dependencies fail it too: the fix-broken pass repairs that.
    case $output in *'locked by another process'*) ;; *) break ;; esac
    tries=$((tries + 1))
    [ "$tries" -lt 60 ] || { echo "$output" >&2; exit 1; }
    sleep 5
  done
  options="-o DPkg::Lock::Timeout=300 -o Acquire::ForceIPv4=true -o Acquire::Retries=3 -o Acquire::http::Timeout=10 -o Acquire::https::Timeout=10 -o Acquire::Languages=none"
  install() { apt-get install -y -qq --fix-broken --no-install-recommends $options "$@" </dev/null >&2; }
  # The first boot has just fetched the package lists, so try them first.
  install "$@" 2>/dev/null || {
    timeout 600 apt-get update -qq -o APT::Update::Error-Mode=any $options </dev/null >&2 && install "$@"
  } ;;
apk)
  wait_for_packages apk || exit 1
  for attempt in 1 2 3; do
    apk --timeout 20 add --no-cache "$@" </dev/null && break
    [ "$attempt" -eq 3 ] || sleep 2
  done ;;
dnf|dnf5|microdnf|yum)
  wait_for_packages dnf dnf5 microdnf yum rpm || exit 1
  case $manager in
    microdnf) microdnf -y install "$@" </dev/null ;;
    yum) yum install -y -q "$@" </dev/null ;;
    *) "$manager" install -y -q "$@" </dev/null || {
        "$manager" clean metadata </dev/null &&
          "$manager" install -y -q --setopt=zchunk=False "$@" </dev/null
      } ;;
  esac ;;
zypper)
  wait_for_packages zypper rpm || exit 1
  install() { zypper --non-interactive install -y "$@" </dev/null; }
  install "$@" || {
    zypper --non-interactive clean --all </dev/null
    install "$@" || { [ "$?" -eq 106 ] && rpm -q "$@" >/dev/null; }
  } ;;
pacman)
  wait_for_packages pacman || exit 1
  rm -f /var/lib/pacman/db.lck
  pacman -S --noconfirm --needed "$@" </dev/null ||
    pacman -Syu --noconfirm --needed "$@" </dev/null ;;
esac
INSTALL
  umask 022
  stopping
  hash -r
  # git and less are optional. Even a successful install can leave a BusyBox applet.
  needed
  if [ -n "$missing" ]; then
    [ -z "$offline" ] || echo offline >&2
    awk 'NF {line=$0} END {if (line) print substr(line,1,300)}' "$log" >&2
    echo no-packages
    exit 0
  fi
  rm -f "$log"
  trap - EXIT
fi

# Sudo looks up the guest's host name, even on disks without a hostname command.
name=$(hostname 2>/dev/null || cat /proc/sys/kernel/hostname)
grep -qwF -- "$name" /etc/hosts 2>/dev/null || printf '127.0.1.1\t%s\n' "$name" >> /etc/hosts

login_shell() {
  if [ -r /etc/shells ]; then
    while read -r path _ || [ -n "$path" ]; do
      case $path in
        /*/bash) if "$path" -c : >/dev/null 2>&1; then echo "$path"; return; fi ;;
      esac
    done < /etc/shells
  fi
  for path in /bin/bash /usr/bin/bash; do
    if "$path" -c : >/dev/null 2>&1; then echo "$path"; return; fi
  done
  command -v bash
}

# shellcheck disable=SC2016 # Bash expands the prompt on each login.
prompt() {
  rc=$1
  if grep -q 'PS1=.*\\h' "$rc" 2>/dev/null; then
    sed -i '/PS1=/s/\\h/${FIRECRAB_SANDBOX:-\\h}/g' "$rc"
  else
    cat >> "$rc" <<'PROMPT'

case $- in
  *i*)
    PS1='\u@${FIRECRAB_SANDBOX:-\h}:\w\$ '
    # Fedora's PROMPT_COMMAND puts the kernel hostname in the tab.
    case $TERM in
      xterm*|rxvt*) PS1='\[\e]0;\u@${FIRECRAB_SANDBOX:-\h}: \w\a\]'$PS1 ;;
    esac ;;
esac
PROMPT
  fi
  # SSH clients open a login shell without the terminal's environment.
  printf '%s\n' 'if [ -z "${FIRECRAB_SANDBOX:-}" ] && [ -r /run/firecrab/shell-name ]; then
    IFS= read -r FIRECRAB_SANDBOX < /run/firecrab/shell-name
fi' >> "$rc"
}

# Replace a skeleton file in one step. A retry leaves an edited file alone.
login_file() (
  file=$home/$1
  [ ! -L "$file" ] || exit 0
  if [ -e "$file" ]; then
    skel=/etc/skel/$1
    [ -f "$skel" ] || skel=/usr/etc/skel/$1
    [ -f "$file" ] && [ -f "$skel" ] || exit 0
    if has cmp; then set -- cmp; else set -- /etc/firecrab/busybox cmp; fi
    "$@" -s "$file" "$skel" || { [ "$?" -eq 1 ] && exit 0; exit 1; }
  fi
  tmp=$(mktemp "$state.login.XXXXXXXX")
  trap 'rm -f "$tmp"' EXIT
  if [ -f "$file" ]; then cat "$file" > "$tmp"; fi
  if [ "$file" = "$home/.bashrc" ]; then
    prompt "$tmp"
  elif grep -q '^[[:space:]]*[^#[:space:]].*\.bashrc' "$tmp"; then
    exit 0
  else
    # shellcheck disable=SC2016 # The login shell expands HOME.
    printf '\n%s\n' '[ ! -f "$HOME/.bashrc" ] || . "$HOME/.bashrc"' >> "$tmp"
  fi
  chmod 0644 "$tmp"
  chown "$user:$(id -g "$user")" "$tmp"
  mv "$tmp" "$file"
)

# Save the name before useradd so a run cut short can finish the same account.
user=$(value user)
if [ -z "$user" ]; then
  for user in "$wanted" dev ''; do
    [ -n "$user" ] || { echo no-name; exit 0; }
    getent passwd "$user" >/dev/null || getent group "$user" >/dev/null ||
      [ -e "/home/$user" ] || [ -L "/home/$user" ] || break
  done
elif [ -z "$(value version)" ] && exists "$user" && [ ! -d "/home/$user" ]; then
  userdel -- "$user"
fi
home=/home/$user
if ! exists "$user"; then
  mkdir -p /home
  save "user=$user" "home=new"
  useradd -m -U -s "$(login_shell)" -d "$home" -- "$user"
fi
if [ "$(value home)" = new ]; then
  login_file .bashrc
  for profile in .bash_profile .bash_login .profile; do
    [ ! -f "$home/$profile" ] || break
  done
  login_file "$profile"
  for file in /root/*; do
    [ -e "$file" ] || [ -L "$file" ] || break
    mkdir -p "$home/.firecrab-earlier-files"
    break
  done
  save "user=$user"
fi
# A leading ! locks the account for sshd. A single * disables password login.
usermod -p '*' -- "$user"
# An image import drops the set-user-ID bit.
chmod u+s "$(command -v sudo)"
mkdir -p /etc/sudoers.d
rule=/etc/sudoers.d/firecrab-shell
printf 'Defaults:%s !targetpw\n%s ALL=(ALL:ALL) NOPASSWD:ALL\n' "$user" "$user" > "$rule.tmp"
chmod 0440 "$rule.tmp"
visudo -cqf "$rule.tmp" >&2
mv "$rule.tmp" "$rule"
[ "$(setpriv --reuid="$user" --regid="$(id -g "$user")" --init-groups sudo -n id -u)" = 0 ] || exit 1
if [ -f /etc/firecrab/ssh/github.pub ]; then migrate_github "$user"; fi
stopping
save "version=$version" "user=$user"
ready
