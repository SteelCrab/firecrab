#!/bin/sh
# Written from podbag 0.6.1 api/shapes.rs, api/objects.rs, api/images.rs, api/system.rs and containers/stats.rs.
set -eu
cd "${0%/*}"
if [ "$1" = run ]; then
    for arg do
        case "$arg" in *"do-not-print"*) exit 88 ;; esac
    done
    if [ "$DEMO" != "do-not-print' x" ]; then exit 89; fi
fi
printf '%s\n' "$*" >>calls
if [ "$1" = images ]; then
    echo 'NAME  DIGEST  SIZE'
    if [ -f pins ]; then cat pins; fi
    exit 0
fi
if [ "$1" = --version ]; then if [ -f old ]; then echo 'podbag 0.6.0'; else echo 'podbag 0.6.1'; fi; exit 0; fi
case "$1 $2" in
    'system dial-stdio')
        [ "$3" = --socket ] && [ "$4" = /run/podbag/docker.sock ] || exit 90
        read -r method path version
        [ "$method" = GET ] || exit 91
        IFS= read -r header
        [ "$header" = "$(printf 'X-Podbag-Observe: 1\r')" ] || exit 91
        while IFS= read -r rest; do :; done
        echo "$path" >>paths
        if [ -f silent ]; then exit 0; fi
        if [ -f refused ]; then exit 1; fi
        if [ "$path" = /networks ] && [ -f swarm ]; then
            printf 'HTTP/1.1 503 Unavailable\r\n\r\nunavailable'
            exit 0
        fi
        printf 'HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n'
        case "$path" in
            '/containers/json?all=1') cat containers ;;
            /images/json) cat images ;;
            /volumes) cat volumes ;;
            /networks) cat networks ;;
            /system/df) if [ -f disk ]; then cat disk; else echo '{"Volumes":[{"Name":"db-data","UsageData":{"Size":84,"RefCount":0}}]}'; fi ;;
            *) exit 92 ;;
        esac
        ;;
    'pull alpine:latest')
        printf 'Pulling alpine (2 layers)\n  layer 1 fff: already exists\n  layer 2 aaa: done (4.2 MB)\n' >&2 ;;
    'stats --no-stream')
        echo 'CONTAINER ID   NAME   CPU %   MEM USAGE / LIMIT   MEM %   NET I/O       BLOCK I/O   PIDS'
        echo '0123456789ab   web    1.50%   2.312MiB / 8GiB     0.03%   1.05kB / 0B   0B / 0B     2'
        ;;
    'volume create')
        if [ "$3" = --label ] && [ ! -f external ]; then printf '%s\n' "$4" >owner; fi ;;
    'volume inspect') printf '{"io.firecrab.owner": "%s"}\n' "$(cut -d = -f 2 owner)" ;;
    'volume rm') rm -f owner ;;
    'compose -f')
        [ "$PODBAG_COMPOSE_PROVIDER" = native ] || exit 93
        if [ -f compose-error ]; then echo 'podbag compose: service changed' >&2; exit 1; fi
        if [ "$6" = config ]; then
            case "$7" in
                --services) printf 'front\napi\ndb\n' ;;
                -q) : ;;
                *) exit 94 ;;
            esac
        fi
        if [ "$6" = ps ] && [ -f members ]; then cat members; fi
        ;;
    'run -d')
        if [ -f check-args ]; then
            while [ "$#" -gt 0 ] && [ "$1" != nginx:1.29 ]; do shift; done
            [ "$#" -eq 6 ] && [ "$2" = server ] && [ "$3" = '/data dir' ] &&
                [ "$4" = '$(touch injected)' ] && [ "$5" = "a'b" ] && [ -z "$6" ] || exit 95
            touch args-ok
        fi
        if [ -f fail ]; then
            printf 'podbag: could not run\ncause: bad option\nfix: check it\n' >&2
            exit 125
        fi
        printf '%064d\n' 1 ;;
    'top web') printf 'UID PID PPID CMD\nroot 1 0 nginx\n' ;;
    'engine --target')
        if [ "$4" = logs ]; then
            printf 'ready\n\033[31m<hello>\377\n'
        fi ;;
esac
