#!/bin/sh
# The libraries that programs need, as an .rpm names them: paths on stdin,
# requirements on stdout, like rpm's own find-requires. cargo-generate-rpm's
# own list also takes the versions a program can do without (weak symbols),
# written in a way that nothing provides, and dnf then refuses the package.
set -eu

while IFS= read -r file || [ -n "$file" ]; do
    LC_ALL=C objdump -p "$file" 2>/dev/null | awk '
        /file format elf64/ { bits = "(64bit)" }
        $1 == "NEEDED" { print $2 "()" bits }
        /required from / { sub(/:$/, "", $3); library = $3; next }
        # Hash, flags (02: weak), index, version.
        library && $1 ~ /^0x/ && $2 != "0x02" { print library "(" $4 ")" bits }
    '
done | sort -u
