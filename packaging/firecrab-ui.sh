#!/bin/sh
# A desktop package installed later takes precedence, even with a cached PATH.
set -eu
package=/usr/bin/firecrab-ui
if [ -x "$package" ] && [ ! "$package" -ef "$0" ]; then
    exec "$package" "$@"
fi
launcher=$(readlink -f "$0")
exec "${launcher%.sh}" "$@"
