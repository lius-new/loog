#!/bin/sh
# POSIX shell validator for tab-separated inventory manifests.
set -eu

program=${0##*/}
manifest=''
strict=0

while getopts 'm:sh' option; do
    case "$option" in
        m) manifest=$OPTARG ;;
        s) strict=1 ;;
        h) printf 'Usage: %s -m MANIFEST [-s]\n' "$program"; exit 0 ;;
        *) exit 2 ;;
    esac
done
shift "$((OPTIND - 1))"

if [ ! -f "$manifest" ]; then
    printf '%s: manifest is not a readable file\n' "$program" >&2
    exit 2
fi

validate() {
    awk -F '\t' -v strict="$strict" '
        BEGIN { total = 0; invalid = 0 }
        NR == 1 {
            if ($1 != "sku" || $2 != "depot" || $3 != "count") {
                print "Invalid header" > "/dev/stderr"
                exit 2
            }
            next
        }
        {
            if (NF != 3 || $1 !~ /^[A-Z]+-[0-9]+$/ || $3 !~ /^[0-9]+$/) {
                printf "Invalid line %d: %s\n", NR, $0 > "/dev/stderr"
                invalid++
                next
            }
            if (($1 SUBSEP $2) in seen) {
                printf "Repeated SKU/depot on line %d\n", NR > "/dev/stderr"
                invalid++
                next
            }
            seen[$1 SUBSEP $2] = 1
            total += $3
            by_depot[$2] += $3
        }
        END {
            for (depot in by_depot) {
                printf "%s\t%d\n", depot, by_depot[depot]
            }
            printf "total=%d invalid=%d\n", total, invalid
            if (strict && invalid) exit 1
        }
    ' "$1"
}

if result=$(validate "$manifest"); then
    printf '%s\n' "$result" | LC_ALL=C sort
else
    printf 'Manifest rejected: %s\n' "$manifest" >&2
    exit 1
fi

cat <<'MESSAGE'
Validation complete. The source manifest was not modified.
Review totals by depot before importing additional inventory.
MESSAGE
