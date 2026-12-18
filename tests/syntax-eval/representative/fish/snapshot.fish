# Produce a local directory snapshot and optionally archive it.
set -g SNAPSHOT_FORMAT 2
set -g DEFAULT_LIMIT 20

function snapshot_help
    printf '%s\n' 'Usage: snapshot.fish [--limit N] [--archive PATH] directory' \
        '  --limit N       Number of files included in the overview' \
        '  --archive PATH  Write a gzip compressed manifest'
end

function normalize_path --argument-names value
    if not test -d "$value"
        printf 'Directory unavailable: %s\n' "$value" >&2
        return 2
    end
    path resolve -- "$value"
end

function write_manifest --argument-names directory limit
    set -l names (find "$directory" -maxdepth 2 -type f -print0 | string split0)
    set -l count (count $names)
    printf '# format=%s\n' "$SNAPSHOT_FORMAT"
    printf '# root=%s\n' "$directory"
    printf '# files=%d\n' $count

    set -l index 0
    for name in (printf '%s\n' $names | sort)
        set index (math $index + 1)
        if test $index -gt "$limit"
            break
        end
        set -l relative (string replace -- "$directory/" '' "$name")
        set -l bytes (wc -c < "$name" | string trim)
        printf '%s\t%s\n' "$bytes" "$relative"
    end
end

function archive_manifest --argument-names directory limit archive_path
    set -l temp_path (mktemp)
    if not write_manifest "$directory" "$limit" > "$temp_path"
        rm -f -- "$temp_path"
        return 1
    end

    if gzip -c "$temp_path" > "$archive_path"
        printf 'Manifest written: %s\n' "$archive_path"
        rm -f -- "$temp_path"
        return 0
    end

    rm -f -- "$temp_path"
    printf 'Could not archive %s\n' "$archive_path" >&2
    return 1
end

function main --description 'Generate a compact filesystem snapshot'
    argparse 'h/help' 'l/limit=' 'a/archive=' -- $argv
    or return 2

    if set -q _flag_help
        snapshot_help
        return 0
    end
    if test (count $argv) -ne 1
        snapshot_help >&2
        return 2
    end

    set -l directory (normalize_path $argv[1]); or return $status
    set -l limit_value $DEFAULT_LIMIT
    if set -q _flag_limit
        if not string match -rq '^[1-9][0-9]*$' -- $_flag_limit
            printf '%s\n' '--limit must be a positive integer' >&2
            return 2
        end
        set limit_value $_flag_limit
    end

    switch (set -q _flag_archive; and echo archive; or echo stdout)
        case archive
            archive_manifest "$directory" "$limit_value" "$_flag_archive"
        case stdout
            write_manifest "$directory" "$limit_value"
    end
end

main $argv
