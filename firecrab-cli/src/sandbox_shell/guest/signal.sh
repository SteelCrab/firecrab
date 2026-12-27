# signal.sh — passes a signal to the job that session.sh recorded: <job> <INT|TERM|HUP>
# Exit code 3: the job has not started yet, or it has already ended.
pid=$(cat "$HOME/.firecrab-job-$1" 2>/dev/null) && [ -n "$pid" ] || exit 3
kill -s "$2" -- "-$pid"
