/Running post-transaction hooks/ {exit}
/^Get:[0-9]+ / && !seen[$1]++ {
    n=$(NF-1); sub(/^\[/,"",n)
    unit=$NF; sub(/\]$/,"",unit)
    if (unit=="B") bytes+=n
    if (unit=="kB") bytes+=n*1000
    if (unit=="MB") bytes+=n*1000000
    if (unit=="GB") bytes+=n*1000000000
}
/^Unpacking / && !opened[$2]++ { unpacked++ }
/^Setting up / && !done[$3]++ { installed++ }
/^Removing [^ ]+ \(/ && !gone[$2]++ { removed++ }
/^(\(|\[) *[0-9]+\/ *[0-9]+(\)|\]) +(Installing|Upgrading):? / ||
/^[[:space:]]+(Installing|Updating|Upgrading)[[:space:]]+: / ||
/^(installing|upgrading) .*\.\.\./ { installed++ }
/^(\(|\[) *[0-9]+\/ *[0-9]+(\)|\]) +(Purging|Removing):? / ||
/^[[:space:]]+Erasing[[:space:]]+: / ||
/^removing .*\.\.\./ { removed++ }
END { printf "%.0f %d %d %d\n", bytes, unpacked, installed, removed }
