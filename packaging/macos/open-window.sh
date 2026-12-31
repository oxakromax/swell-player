#!/bin/bash
# Opens Swell for a while, takes a picture of the screen and checks that it is
# still running: what `--help` cannot tell (the graphics, the fonts).
#
#   packaging/macos/open-window.sh PROGRAM PICTURE.png [SECONDS]
set -euo pipefail

program=$1
picture=$2
seconds=${3:-25}
log=${picture%.*}.log

RUST_LOG=info RUST_BACKTRACE=1 "$program" 2>"$log" &
swell=$!
sleep "$seconds"
screencapture -x "$picture" || echo "::warning::no picture of the screen"
if ! kill -0 "$swell" 2>/dev/null; then
    cat "$log"
    echo "::error::Swell ended by itself" >&2
    exit 1
fi
# It quits cleanly when asked to.
kill -TERM "$swell"
for _ in 1 2 3 4 5 6 7 8 9 10; do
    kill -0 "$swell" 2>/dev/null || break
    sleep 1
done
cat "$log"
if kill -0 "$swell" 2>/dev/null; then
    kill -KILL "$swell"
    echo "::error::Swell did not quit" >&2
    exit 1
fi
echo "Swell opened and quit"
