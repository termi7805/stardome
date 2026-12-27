options=$1 status=$2 filter=$3 input=$4 memory=$5 tasks=$6 ip=$7 blocked=$8
shift 8
group=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
if [ "$(cat "$group/memory.max")" != "$memory" ] || [ "$(cat "$group/pids.max")" != "$tasks" ]; then
    echo '{"limits": false}' > "$status"
    exit 1
fi
ulimit -c 0
for net in $blocked; do
    "$ip" route add unreachable "$net" || exit 1
done
exec /usr/bin/bwrap --args 9 --json-status-fd 8 --seccomp 7 -- "$@" \
    9< "$options" 8> "$status" 7< "$filter" < "$input"
