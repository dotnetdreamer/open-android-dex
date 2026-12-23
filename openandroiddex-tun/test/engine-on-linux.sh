#!/usr/bin/env bash
# The engine against a real kernel: curl, dig and plain sockets go out through
# a real adapter of this container, and what the engine makes of them is read
# at both ends (the program's, and the stand-in relay's and website's).
#
# Run from the crate's folder (see README.md there):
#   docker build -t oadx-tun-test test
#   docker run --rm --cap-add NET_ADMIN --device /dev/net/tun -v "$PWD":/src:ro \
#     -v oadx-tun-target:/target -v oadx-tun-registry:/root/.cargo/registry oadx-tun-test bash /src/test/engine-on-linux.sh
#
# Addresses: 198.18.0.0/15 is the adapter's own range (names get theirs from
# it), 203.0.113.0/24 stands for the internet's addresses, routed into the
# adapter here as "every address" is on Windows.
set -u
pass=0
fail=0
ok() { pass=$((pass + 1)); echo "PASS  $1"; }
bad() { fail=$((fail + 1)); echo "FAIL  $1"; }
check() { if eval "$2"; then ok "$1"; else bad "$1   [$2]"; fi; }
in_range() { [[ "$1" =~ ^198\.(18|19)\.[0-9]+\.[0-9]+$ ]] && [ "$1" != 198.18.0.1 ] && [ "$1" != 198.18.0.2 ]; }
ask() { dig +short +tries=1 +time=3 "$@" 2>/dev/null | head -1; }
status_of() { dig +tries=1 +time=3 "$@" 2>/dev/null | sed -n 's/.*status: \([A-Z]*\).*ANSWER: \([0-9]*\).*/\1 \2/p; s/.*status: \([A-Z]*\).*/\1/p' | head -1; }
answers_of() { dig +tries=1 +time=3 "$@" 2>/dev/null | sed -n 's/.*ANSWER: \([0-9]*\).*/\1/p' | head -1; }
count() { grep COUNT /tmp/engine.log | tail -1 | sed -n "s/.*$1=\([0-9]*\).*/\1/p"; }

cd /src || exit 1
echo "== build"
cargo build --example engine-on-linux 2>&1 | tail -2
[ -x /target/debug/examples/engine-on-linux ] || { echo "no build"; exit 1; }

python3 /src/test/stand-ins.py > /tmp/stand-ins.log 2>&1 &
until grep -q STAND_INS_READY /tmp/stand-ins.log 2>/dev/null; do sleep 0.2; done
BIG=$(awk '/BIG_SHA256/ {print $2}' /tmp/stand-ins.log)
: > /tmp/heads.log
/target/debug/examples/engine-on-linux --relay 127.0.0.1:47999 --name oadx0 2> /tmp/engine.log &
ENGINE=$!
for _ in $(seq 50); do grep -q READY /tmp/engine.log && break; kill -0 $ENGINE 2>/dev/null || break; sleep 0.2; done
grep -q READY /tmp/engine.log || { echo "the engine did not start"; cat /tmp/engine.log; exit 1; }
ip route add 203.0.113.0/24 dev oadx0
echo "== the adapter: $(ip -4 -o addr show oadx0 | awk '{print $2, $4}'), routes: $(ip route show dev oadx0 | tr '\n' ';')"
uname -sr

echo "== names"
A=$(ask @198.18.0.2 site.example A)
check "a name gets an address of the adapter's range ($A)" 'in_range "$A"'
check "the same name asked again keeps the address" '[ "$(ask @198.18.0.2 SITE.example. A)" = "$A" ]'
B=$(ask @198.18.0.2 other.example A)
check "another name gets another address ($B)" 'in_range "$B" && [ "$B" != "$A" ]'
check "an IPv6 address is said not to be there (NOERROR, no answer)" '[ "$(dig +tries=1 +time=3 @198.18.0.2 site.example AAAA | grep -c "status: NOERROR")" = 1 ] && [ "$(answers_of @198.18.0.2 site.example AAAA)" = 0 ]'
check "a browser's service record is said not to be there" '[ "$(dig +tries=1 +time=3 @198.18.0.2 site.example TYPE65 | grep -c "status: NOERROR")" = 1 ] && [ "$(answers_of @198.18.0.2 site.example TYPE65)" = 0 ]'
check "a text record is left to other name servers (SERVFAIL)" '[ "$(dig +tries=1 +time=3 @198.18.0.2 site.example TXT | grep -c "status: SERVFAIL")" = 1 ]'
check "a name of the local network is left to other name servers" '[ "$(dig +tries=1 +time=3 @198.18.0.2 printer.local A | grep -c "status: SERVFAIL")" = 1 ] && [ "$(dig +tries=1 +time=3 @198.18.0.2 nas A | grep -c "status: SERVFAIL")" = 1 ]'
C=$(ask @203.0.113.53 elsewhere.example A)
check "a question sent to another name server's address is answered by the adapter ($C)" 'in_range "$C"'
D=$(ask +tcp @198.18.0.2 overtcp.example A)
check "a question over a connection is answered ($D)" 'in_range "$D"'

echo "== connections"
check "a connection to a name's address reaches the website" '[ "$(curl -s --max-time 10 --resolve site.example:8081:$A http://site.example:8081/hello)" = "hello from the website" ]'
check "the relay was asked for the name, with the program's line" 'grep -q "^CONNECT site.example:8081 HTTP/1.1 | Host: site.example:8081 | X-Oadx-From: 4242$" /tmp/heads.log'
check "a connection to an address no name was asked for reaches the website" '[ "$(curl -s --max-time 10 http://203.0.113.9:8081/hello)" = "hello from the website" ]'
check "the relay was asked for the address" 'grep -q "^CONNECT 203.0.113.9:8081 HTTP/1.1 | " /tmp/heads.log'

t0=$(date +%s.%N)
GOT=$(curl -s --max-time 120 http://203.0.113.9:8081/big | sha256sum | awk '{print $1}')
t1=$(date +%s.%N)
check "40 MB come down whole ($(awk "BEGIN {printf \"%.0f\", 40 / ($t1 - $t0)}") MB/s)" '[ "$GOT" = "$BIG" ]'
head -c 20000000 /dev/urandom > /tmp/up.bin
UP=$(sha256sum /tmp/up.bin | awk '{print $1}')
t0=$(date +%s.%N)
GOT=$(curl -s --max-time 120 -H 'Expect:' --data-binary @/tmp/up.bin http://203.0.113.9:8081/up)
t1=$(date +%s.%N)
check "20 MB go up whole ($(awk "BEGIN {printf \"%.0f\", 20 / ($t1 - $t0)}") MB/s)" '[ "$GOT" = "$UP" ]'

rm -f /tmp/par.*
CURLS=""
for i in $(seq 200); do
  curl -s --max-time 60 "http://203.0.113.$((i % 250 + 1)):8081/hello" > /tmp/par.$i &
  CURLS="$CURLS $!"
done
# Only the 200: the stand-ins and the engine are this shell's own too, and never end.
wait $CURLS
check "200 connections at once all reach the website" '[ "$(cat /tmp/par.* | grep -c "^hello from the website$")" = 200 ]'

BLOCKED=$(ask @198.18.0.2 blocked.example A)
t0=$(date +%s)
OUT=$(curl -s --max-time 10 --resolve blocked.example:8081:"$BLOCKED" http://blocked.example:8081/hello)
RC=$?
check "a connection the relay refuses ends for the program at once, with none of the refusal's words (curl $RC, $(($(date +%s) - t0)) s)" '[ "$RC" != 0 ] && [ "$RC" != 28 ] && [ -z "$OUT" ] && [ $(($(date +%s) - t0)) -le 3 ]'
t0=$(date +%s)
curl -s --max-time 8 http://198.19.200.200:8081/hello > /dev/null
RC=$?
check "a connection to an address of the range no name has ends at once (curl $RC, $(($(date +%s) - t0)) s)" '[ "$RC" != 0 ] && [ "$RC" != 28 ] && [ $(($(date +%s) - t0)) -le 3 ]'
check "the relay was not asked for the address no name has" '! grep -q "198.19.200.200" /tmp/heads.log'
# The same two ends, many times over: a connection given up the instant the stack hands it over was
# left open for the program by the stack (72 of 80, 2026-11-26), which one try alone can miss.
hung=0; codes=""
for i in $(seq 60); do
  curl -s --max-time 3 "http://198.19.201.$i:8081/hello" > /dev/null; rc=$?
  [ "$rc" = 28 ] && hung=$((hung + 1)); codes="$codes $rc"
done
check "60 connections to addresses no name has all end at once (left open: $hung; curl's codes: $(echo $codes | tr ' ' '\n' | sort | uniq -c | tr '\n' ' '))" '[ "$hung" = 0 ]'
hung=0; codes=""
for i in $(seq 60); do
  curl -s --max-time 3 --resolve blocked.example:8081:"$BLOCKED" http://blocked.example:8081/hello > /dev/null; rc=$?
  [ "$rc" = 28 ] && hung=$((hung + 1)); codes="$codes $rc"
done
check "60 connections the relay refuses all end at once (left open: $hung; curl's codes: $(echo $codes | tr ' ' '\n' | sort | uniq -c | tr '\n' ' '))" '[ "$hung" = 0 ]'
check "a relay that takes 3 s to answer still gets what the program sent meanwhile" '[ "$(curl -s --max-time 15 --resolve slow.example:8081:"$(ask @198.18.0.2 slow.example A)" http://slow.example:8081/hello)" = "hello from the website" ]'

HALF=$(python3 - <<'PY'
import socket
s = socket.create_connection(("203.0.113.9", 8081), timeout=10)
s.sendall(b"GET /hello HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
s.shutdown(socket.SHUT_WR)
got = b""
while True:
    d = s.recv(4096)
    if not d:
        break
    got += d
print(got.decode().splitlines()[-1])
PY
)
check "a program that has finished sending still gets the whole answer" '[ "$HALF" = "hello from the website" ]'

echo "== a connection that says nothing for 75 s"
IDLE=$(python3 - <<'PY'
import socket, time
s = socket.create_connection(("203.0.113.9", 8082), timeout=10)
f = s.makefile("rwb")
f.write(b"one\n"); f.flush()
a = f.readline().strip().decode()
time.sleep(75)
try:
    f.write(b"two\n"); f.flush()
    b = f.readline().strip().decode()
except OSError as e:
    b = "broken: %s" % e
print(a + " / " + b)
PY
)
check "the connection is still there after 75 s of nothing ($IDLE)" '[ "$IDLE" = "echo one / echo two" ]'

echo "== what is not carried"
python3 -c 'import socket; s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.sendto(b"x" * 50, ("203.0.113.9", 4433))'
sleep 1.5
check "UDP that is not a name question is dropped, and said so in the log" 'grep -q "to 203.0.113.9:4433 is not carried" /tmp/engine.log'
check "what is dropped is counted ($(count dropped))" '[ "$(count dropped)" -ge 1 ]'

echo "== the engine after all this"
sleep 1
check "the engine is still running" 'kill -0 $ENGINE 2>/dev/null'
check "the engine did not panic" '! grep -qi "panicked" /tmp/engine.log'
echo "   $(grep COUNT /tmp/engine.log | tail -1)"
echo "   requests the relay saw: $(wc -l < /tmp/heads.log)"
check "the counts add up: carried, refused and names are all counted" '[ "$(count carried)" -ge 205 ] && [ "$(count refused)" -ge 61 ] && [ "$(count names)" -ge 9 ]'
kill $ENGINE 2>/dev/null
sleep 0.5
check "with the engine gone the adapter is gone" '! ip link show oadx0 >/dev/null 2>&1'

echo
echo "RESULT: $pass passed, $fail failed"
[ "$fail" = 0 ]
