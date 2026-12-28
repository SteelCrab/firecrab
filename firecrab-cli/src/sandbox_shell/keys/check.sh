# Test only this identity, even if the account has another GitHub login.
code=0
output=$(LC_ALL=C ssh -F "$1" -T -o BatchMode=yes -o ConnectTimeout=10 \
    -o IdentityAgent=none -o IdentitiesOnly=yes -o UserKnownHostsFile=/dev/null \
    -o StrictHostKeyChecking=yes -i "$2" git@github.com </dev/null 2>&1) || code=$?
if [ "$code" -eq 1 ]; then
    name=$(printf '%s\n' "$output" | sed -n 's|^Hi \([a-zA-Z0-9_.-][a-zA-Z0-9_.-]*\(/\{1\}[a-zA-Z0-9_.-][a-zA-Z0-9_.-]*\)\{0,1\}\)!.*|\1|p' | head -n 1)
    if [ -n "$name" ]; then
        printf 'connected %s\n' "$name"
        exit 0
    fi
fi
case $output in
    *"Host key verification failed"*|*"REMOTE HOST IDENTIFICATION"*) echo hostkey ;;
    *"Too many authentication failures"*) echo auth ;;
    *"Permission denied"*) echo denied ;;
    *) echo network ;;
esac
