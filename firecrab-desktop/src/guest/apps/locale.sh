if command -v locale >/dev/null; then
    available=$(LC_ALL=C locale -a | awk -v lang='@language@' '
        BEGIN {lang=tolower(lang); sub(/\..*/, "", lang); split(lang,a,"_")}
        {
            v=tolower($0)
            if (!sub(/\.utf-?8$/, "", v)) next
            if (v==lang) {exact=$0; exit}
            if (v=="c") fallback="C.UTF-8"
            if (same=="" && (v==a[1] || index(v,a[1] "_")==1)) same=$0
        }
        END {print (exact!="" ? exact : (same!="" ? same : fallback))}')
    if [ -n "$available" ]; then unset LC_ALL; export LANG="$available"; fi
fi
