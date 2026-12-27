# /run is fresh tmpfs on each boot. Reapply the image's directory rules after
# first-boot packages are configured, before starting any OCI services.
# Without /run/nologin: it refuses every login but root's until systemd removes it
# at the end of the boot, and by now systemd may have done so already.
if command -v systemd-tmpfiles >/dev/null 2>&1 &&
    ! systemd-tmpfiles --create --boot --prefix=/run --prefix=/var/run --exclude-prefix=/run/nologin; then
  echo "FIRECRAB_RUNTIME_FAILED tmpfiles" >&2
  exit 1
fi
