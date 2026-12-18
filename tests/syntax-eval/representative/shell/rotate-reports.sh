#!/usr/bin/env bash
# Archive dated reports under a temporary directory, then move them atomically.
set -Eeuo pipefail

readonly PROGRAM=${0##*/}
readonly DEFAULT_KEEP=14
dry_run=false
keep_days=$DEFAULT_KEEP
root_dir=''
archive_dir=''
tmp_dir=''

usage() {
    cat <<'USAGE'
Usage: rotate-reports.sh --root DIRECTORY --archive DIRECTORY [--keep DAYS] [--dry-run]

Archives files named YYYY-MM-DD-report.json. Existing archives are preserved.
USAGE
}

die() {
    local message=$1
    printf '%s: %s\n' "$PROGRAM" "$message" >&2
    exit 2
}

cleanup() {
    local result=$?
    if [[ -n $tmp_dir && -d $tmp_dir ]]; then
        rm -rf -- "$tmp_dir"
    fi
    exit "$result"
}
trap cleanup EXIT
trap 'die "operation interrupted"' INT TERM

while (($# > 0)); do
    case "$1" in
        --root) (($# >= 2)) || die 'missing root'; root_dir=$2; shift 2 ;;
        --archive) (($# >= 2)) || die 'missing archive'; archive_dir=$2; shift 2 ;;
        --keep) (($# >= 2)) || die 'missing days'; keep_days=$2; shift 2 ;;
        --dry-run) dry_run=true; shift ;;
        --help|-h) usage; exit 0 ;;
        *) die "unknown argument: $1" ;;
    esac
done

[[ -d $root_dir ]] || die 'root must be an existing directory'
[[ -n $archive_dir ]] || die 'archive directory is required'
[[ $keep_days =~ ^[0-9]+$ && ${#keep_days} -le 3 ]] || die 'expected nonnegative days'

if ! $dry_run; then
    mkdir -p -- "$archive_dir"
    tmp_dir=$(mktemp -d "$archive_dir/.pending-XXXXXX")
fi

declare -A summary=([written]=0 [skipped]=0)
declare -a archived=()

while IFS= read -r -d '' report; do
    filename=${report##*/}
    if [[ ! $filename =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}-report\.json$ ]]; then
        summary[skipped]=$((summary[skipped] + 1))
        continue
    fi
    date_part=${filename%-report.json}
    destination="$archive_dir/$date_part.json.gz"
    if [[ -e $destination ]]; then
        printf 'Skip existing archive: %s\n' "$destination"
        summary[skipped]=$((summary[skipped] + 1))
        continue
    fi

    if $dry_run; then
        printf 'Would archive %q → %q\n' "$report" "$destination"
    else
        temporary="$tmp_dir/${date_part}.json.gz"
        gzip --stdout -- "$report" >"$temporary"
        mv -n -- "$temporary" "$destination"
    fi
    archived+=("$destination")
    summary[written]=$((summary[written] + 1))
done < <(find "$root_dir" -maxdepth 1 -type f -name '*-report.json' -mtime "+$keep_days" -print0)

printf '\n%s\n' 'Archive summary'
printf '  written=%d skipped=%d dry_run=%s\n' "${summary[written]}" "${summary[skipped]}" "$dry_run"
for filename in "${archived[@]}"; do
    printf '  %s\n' "$filename"
done
