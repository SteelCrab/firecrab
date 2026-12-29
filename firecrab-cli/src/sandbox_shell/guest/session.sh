# session.sh — runs one command, or a login shell when there is none.
# FIRECRAB_JOB is set when there is no terminal to deliver signals: it names the file signal.sh reads.
job=${FIRECRAB_JOB:+$HOME/.firecrab-job-$FIRECRAB_JOB}
unset FIRECRAB_JOB
[ ! -t 1 ] || tput longname >/dev/null 2>&1 || export TERM=xterm-256color
# With a trap of its own, this shell outlives Ctrl-C and can report the exit code.
# A signal that comes before the program starts is remembered: the program is then not started.
unset early
trap 'early=130' INT
trap 'early=131' QUIT
[ -z "$job" ] || { trap 'early=143' TERM; trap 'early=129' HUP; }
if [ "$#" -eq 0 ] && [ -t 1 ] && rmdir "$HOME/.firecrab-earlier-files" 2>/dev/null; then
    printf '\033[2m%s\033[0m\n' 'Your earlier files are in /root. sudo ls /root'
fi
[ "$#" -gt 0 ] || set -- "${SHELL:-/bin/bash}" -l
# On EXIT, because a command such as `exit` ends this shell itself.
[ -z "$job" ] || trap 'rm -f -- "$job"' EXIT
# Renamed into place, so that signal.sh never reads a half-written file.
[ -z "$job" ] || (umask 077; echo $$ > "$job.tmp" && mv "$job.tmp" "$job")
[ -z "$early" ] || exit "$early"
"$@"
# Keeps "$@" from being last: a shell may exec its last command, and then death by a signal reads as 255.
exit "$?"
