#!/bin/bash
# run.sh -- the tests of the Messages program, in containers that are gone afterwards. Needs only
# Docker; run it from Git Bash on Windows or any shell on Linux.
#
#   ./run.sh                 everything behind the windows, built with the address and undefined
#                            behaviour sanitizers: unit.c, then phone.c, which starts a pretend
#                            phone (fake_phone.py) for each test and breaks what can break
#   ./run.sh phone /send     only these of phone.c           ./run.sh unit
#   ./run.sh storm [N] [SEED [hidden]]   everything breaks at random moments, N rounds of it, and every
#                            text has to go out exactly once, also when two programs run on the same
#                            files. hidden: with a phone that does not show what it sent (storm.py)
#   ./run.sh systems         the finished program (../build.sh first) on the Linux systems it is
#                            for: that each has every library and every function it asks for
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1      # Git Bash would turn /phone into C:/Program Files/Git/phone

IMAGE=${OADX_PHONE_IMAGE:-openandroiddex-phone:bookworm}-tools
HERE=$(pwd -W 2>/dev/null || pwd)

# What to run, with the tests built: $1 is a shell's words.
tests() {
  docker build -q --target tools -t "$IMAGE" . >/dev/null
  # Without random addresses: this compiler's sanitizer and a new kernel's idea of them do not go
  # together, and Docker's usual rules forbid to switch them off.
  # /small is a disk that is full soon.
  docker run --rm --cpus 4 --memory 4g --security-opt seccomp=unconfined -v "$HERE:/phone:ro" -w /phone --tmpfs /small:size=1m,mode=1777 \
    -e TEST_SMALL=/small -e STORM_SMALL=/small \
    -e TEST_DIR=/phone/test -e ASAN_OPTIONS=detect_leaks=1 -e G_SLICE=always-malloc -e PYTHONDONTWRITEBYTECODE=1 "$IMAGE" sh -c '
      set -e
      make -s -j4 OUT=/tmp/t SAFE=1 tests
      setarch "$(uname -m)" -R sh -ec "$@"' sh "$@"
}

# LD_BIND_NOW has every function looked up at the start, so one that is missing is found at once.
systems() {
  local ok=0 image how said
  while read -r image how; do
    said=$(docker run --rm --cpus 4 --memory 4g -v "$HERE/build/bin:/bin-to-try:ro" "$image" sh -c \
      "($how) >/dev/null 2>&1; echo \"\$1: \$(LD_BIND_NOW=1 /bin-to-try/\$(uname -m)/oadx-phone --version 2>&1)\"" sh "$image") || true
    echo "$said"
    [[ $said == *": $(cat guest/usr/local/lib/oadx-phone/version)" ]] || ok=1
  done <<'LIST'
ghcr.io/void-linux/void-glibc:latest xbps-install -Syu xbps && xbps-install -y gtk+3
debian:bookworm-slim apt-get update && apt-get install -y --no-install-recommends libgtk-3-0
ubuntu:24.04 apt-get update && apt-get install -y --no-install-recommends libgtk-3-0t64
LIST
  return $ok
}

case ${1:-} in
  '') tests '/tmp/t/unit; /tmp/t/phone' ;;
  unit) tests /tmp/t/unit ;;
  phone) tests '/tmp/t/phone ${1:+-p "$1"}' phone "${2:-}" ;;
  # Its programs are killed, so what they still hold is no leak.
  storm) tests 'ASAN_OPTIONS=detect_leaks=0; export ASAN_OPTIONS; bad=0
      for k in send two read; do python3 test/storm.py $k /tmp/t/phone "$@" || bad=1; done; exit $bad' storm "${@:2}" ;;
  systems) systems ;;
  *) sed -n '2,13s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
