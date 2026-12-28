#!/bin/bash
# Runs one scenario over the system ssh, between two isolated networks on this machine.
# Needs root on Linux with ip, sshd and /dev/net/tun. Changes nothing outside its own
# network namespaces and a temporary folder, and removes both at the end.
#   run.sh <name> <one-way ms> <jitter ms> <bytes/s> <keys> <bulk bytes> <window> <outage ms>
set -e
BIN=${BIN:-target/release/remote-typing}; BIN=$(realpath "$BIN")
N=$1; ID=$((RANDOM % 9000 + 1000)); A=rtc$ID; B=rts$ID; W=$(mktemp -d); chmod 700 "$W"
cp "$BIN" "$W/rt"
cleanup() {
  pkill -f "$W/" 2>/dev/null || true
  ip netns del $A 2>/dev/null || true; ip netns del $B 2>/dev/null || true
  rm -rf "$W"
}
trap cleanup EXIT
mkfifo "$W/ctl"; exec 3<>"$W/ctl"
"$W/rt" delaynet $A $B "$2" "$3" "$4" <&3 &
sleep 0.3
ip netns add $A; ip netns add $B
ip link set $A netns $A; ip link set $B netns $B
ip -n $A addr add 10.99.0.1 peer 10.99.0.2 dev $A; ip -n $A link set $A up
ip -n $B addr add 10.99.0.2 peer 10.99.0.1 dev $B; ip -n $B link set $B up
ssh-keygen -q -t ed25519 -N '' -f "$W/host"; ssh-keygen -q -t ed25519 -N '' -f "$W/key"
cp "$W/key.pub" "$W/authorized"
echo "[10.99.0.2]:2222 $(cut -d' ' -f1,2 "$W/host.pub")" > "$W/known"
printf '%s\n' "Port 2222" "HostKey $W/host" "AuthorizedKeysFile $W/authorized" "PidFile $W/pid" \
  "StrictModes no" "PasswordAuthentication no" "UsePAM no" "PermitRootLogin prohibit-password" > "$W/sshd.conf"
mkdir -p /run/sshd
ip netns exec $B /usr/sbin/sshd -D -f "$W/sshd.conf" 2>/dev/null &
sleep 0.5
echo "== $N: round trip $(( $2 * 2 )) ms, jitter $3 ms, $(( $4 / 1000 )) KB/s"
ip netns exec $A ping -c 3 -i 0.2 -q 10.99.0.2 2>/dev/null | tail -1 || true
ip netns exec $A "$W/rt" client "$5" "$6" "$7" "$8" "$W/ctl" \
  ssh -T -F /dev/null -p 2222 -i "$W/key" -o IdentitiesOnly=yes -o UserKnownHostsFile="$W/known" \
  -o BatchMode=yes -o ConnectTimeout=6 root@10.99.0.2 "$W/rt attach $W/sock"
