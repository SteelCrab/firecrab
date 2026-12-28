arch=$(uname -m)
libc=gnu
minor=0
if [ -f /etc/alpine-release ] || ldd --version 2>&1 | grep -qi musl; then
    libc=musl
else
    minor=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk -F. '{print $2+0}')
    minor=${minor:-0}
fi
