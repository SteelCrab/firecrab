# Install a minimal set of essential operational tools on first boot.
# For slim OCI images, run `update` first, then install the minimum required packages.
# If installation fails, do not create the completion stamp; retry on the next boot.
# Distroless images have no package manager, so rely on the basic BusyBox applets.

# Older guests can have an empty stamp on disk without the packages it marked.
stamp=/etc/firecrab/base-packages.ok
packages_busy=0
if [ ! -f "$stamp" ] ||
    { [ ! -s "$stamp" ] && [ -x /usr/bin/apt-get ] && [ ! -x /usr/sbin/sshd ]; }; then
  ok=0
  stage() {
    [ -n "$prestarted_sshd_pid" ] || echo "FIRECRAB_STAGE packages:$1" >/dev/console
  }
  wait_for_packages() {
    waited=0
    while $BB pidof "$@" >/dev/null 2>&1; do
      if [ "$waited" -ge 600 ]; then
        packages_busy=1
        return 1
      fi
      $BB sleep 2
      waited=$((waited + 2))
    done
  }
  if [ -x /usr/bin/apt-get ]; then
    # Bound network work, never the dpkg transaction. Boot has proven IPv4
    # DHCP, but WSL NAT and IPv4-only networks have no external IPv6 route.
    APT_OPTS="-o Acquire::ForceIPv4=true -o Acquire::http::Timeout=10 -o Acquire::https::Timeout=10 \
      -o Acquire::http::ConnectTimeout=5 -o Acquire::https::ConnectTimeout=5 \
      -o Acquire::Retries=3 -o Acquire::Languages=none -o Acquire::PDiffs=false"
    PACKAGES="iputils-ping iproute2 ca-certificates curl procps openssh-server udev"
    apt_stage=
    prepare_apt() {
      wait_for_packages apt apt-get dpkg unattended-upgr || return 1
      # A failed download may already have usable archives for the next try.
      if [ "$apt_stage" = configure ]; then
        /usr/bin/apt-get clean
      fi
      # Missing dependencies can still be supplied by the fix-broken pass.
      env DEBIAN_FRONTEND=noninteractive /usr/bin/dpkg --configure -a || true
    }
    update_indexes() {
      for delay in 0 10 20 40; do
        if [ "$delay" -ne 0 ]; then
          $BB sleep "$delay"
          wait_for_packages apt apt-get dpkg unattended-upgr || return 1
          # An offline mirror alone does not invalidate the local indexes.
          if [ -d /var/lib/apt/lists ] && [ ! -L /var/lib/apt/lists ] &&
              [ -x /usr/bin/apt-cache ] && ! /usr/bin/apt-cache gencaches >/dev/null 2>&1; then
            for index in /var/lib/apt/lists/*_*; do
              [ ! -f "$index" ] || $BB rm -f "$index"
            done
          fi
        fi
        stage update
        if /usr/bin/timeout 600 env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get update -qq \
            -o APT::Update::Error-Mode=any $APT_OPTS; then
          return 0
        else
          echo "FIRECRAB_APT_FAILED stage=update exit=$?" >/dev/console
        fi
      done
      return 1
    }
    apt_install() {
      stage download
      apt_stage=download
      /usr/bin/timeout 600 env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get install -y -qq \
        --fix-broken --no-install-recommends --download-only $APT_OPTS $PACKAGES || return $?
      stage install
      apt_stage=configure
      env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get install -y -qq \
        --fix-broken --no-install-recommends --no-download $PACKAGES
    }
    if prepare_apt && update_indexes; then
      if apt_install || { prepare_apt && apt_install; }; then
        ok=1
      else
        code=$?
        if [ "$packages_busy" -eq 0 ]; then
          echo "FIRECRAB_APT_FAILED stage=$apt_stage exit=$code" >/dev/console
        fi
      fi
    fi
  elif [ -x /usr/bin/dnf ]; then
    stage install
    # Minimal images already provide curl through a mutually exclusive package.
    packages="iputils iproute ca-certificates procps-ng openssh-server"
    command -v curl >/dev/null 2>&1 || packages="$packages curl"
    if /usr/bin/dnf install -y -q $packages; then
      ok=1
    else
      # A container's cached zchunk metadata may be unusable on first boot.
      # Retry once with freshly fetched ordinary metadata. Repository and
      # package signature/checksum verification remain enabled.
      echo "FIRECRAB_DNF_RETRY fresh-metadata" >/dev/console
      /usr/bin/dnf clean metadata \
        && /usr/bin/dnf install -y -q --setopt=zchunk=False \
          $packages && ok=1
    fi
  elif [ -x /usr/bin/microdnf ]; then
    stage install
    /usr/bin/microdnf -y install iputils iproute ca-certificates curl procps-ng openssh-server && ok=1
  elif [ -x /usr/bin/yum ]; then
    stage install
    /usr/bin/yum install -y -q iputils iproute ca-certificates curl procps-ng openssh-server && ok=1
  elif [ -x /sbin/apk ] || [ -x /usr/bin/apk ]; then
    stage install
    apk_path=/sbin/apk
    [ -x "$apk_path" ] || apk_path=/usr/bin/apk
    # A transient mirror/index failure must not leave SSH unavailable until
    # the next reboot. Bound network waits without killing an apk transaction.
    apk_attempt=1
    while [ "$apk_attempt" -le 3 ]; do
      if "$apk_path" --timeout 20 add --no-cache iputils iproute2 ca-certificates curl procps openssh; then
        ok=1
        break
      else
        echo "FIRECRAB_APK_FAILED attempt=$apk_attempt exit=$?" >/dev/console
      fi
      [ "$apk_attempt" -lt 3 ] || break
      $BB sleep 2
      apk_attempt=$((apk_attempt + 1))
    done
  elif [ -x /usr/bin/zypper ]; then
    zypper_install() {
      stage install
      /usr/bin/zypper --non-interactive install -y iputils iproute2 ca-certificates curl procps openssh udev
    }
    if zypper_install; then
      ok=1
    else
      # A start that was cut off can leave empty metadata files that zypper
      # trusts again. Fetch them once more; signatures are still checked.
      echo "FIRECRAB_ZYPPER_RETRY fresh-metadata" >/dev/console
      /usr/bin/zypper --non-interactive clean --all
      if zypper_install; then
        ok=1
      elif [ "$?" -eq 106 ] &&
          /usr/bin/rpm -q iputils iproute2 ca-certificates curl procps openssh udev >/dev/null 2>&1; then
        # 106: zypper skipped a repository, but every package is installed.
        ok=1
      fi
    fi
  elif [ -x /usr/bin/pacman ]; then
    if wait_for_packages pacman; then
      stage install
      $BB rm -f /var/lib/pacman/db.lck
      /usr/bin/pacman -Sy --noconfirm --needed iputils iproute2 ca-certificates curl procps-ng openssh && ok=1
    fi
  else
    ok=1
  fi
  # The marker must never reach disk ahead of the packages it certifies.
  if [ "$packages_busy" -eq 1 ]; then
    echo "FIRECRAB_PACKAGES_FAILED package manager busy (will retry next boot)" >/dev/console
  elif [ "$ok" -eq 1 ] && $BB sync && echo synced > "$stamp"; then
    $BB sync
  else
    echo "FIRECRAB_PACKAGES_FAILED base-packages (will retry next boot)" >/dev/console
  fi
fi
