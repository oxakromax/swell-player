#!/bin/bash
# Opens Swell for a while, takes a picture of the screen and checks that it is
# still running: what `--help` cannot tell (the graphics, the fonts).
#
# When PROGRAM is inside an app, a tidal:// link must reach it too.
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
if [[ $program == *.app/Contents/MacOS/* ]]; then
    app=$(cd "${program%/Contents/MacOS/*}" && pwd)
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"
    open "tidal://album/1"
    sleep 5
    if ! grep -q "handed over 1 link" "$log"; then
        cat "$log"
        echo "::error::a tidal:// link did not reach Swell" >&2
        kill -KILL "$swell"
        exit 1
    fi
fi
screencapture -x "$picture" || echo "::warning::no picture of the screen"
# TEMPORARY: the picture, in the log
sips -Z 900 -s format jpeg -s formatOptions 45 "$picture" --out /tmp/p.jpg >/dev/null && { echo PICTURE; base64 -i /tmp/p.jpg; echo END; }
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
