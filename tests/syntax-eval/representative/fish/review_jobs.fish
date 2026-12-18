#!/usr/bin/env fish
# Inspect a text queue of local jobs and filter by status and owner.
set -l queue_file "$argv[1]"
if test -z "$queue_file"; or not test -f "$queue_file"
    printf 'Usage: review_jobs.fish queue.tsv [owner]\n' >&2
    exit 2
end

set -l selected_owner "$argv[2]"
set -l status_pending 0
set -l status_done 0
set -l status_failed 0

function show_job --argument-names id state owner task_name
    switch $state
        case pending
            set -l marker '…'
            printf '%s %s %s: %s\n' "$marker" "$id" "$owner" "$task_name"
        case done
            printf '✓ %s %s: %s\n' "$id" "$owner" "$task_name"
        case failed
            printf '! %s %s: %s\n' "$id" "$owner" "$task_name"
        case '*'
            printf '? %s (unknown %s)\n' "$id" "$state"
    end
end

while read -l line
    if string match -q '#*' -- "$line"; or test -z "$line"
        continue
    end
    set -l columns (string split -m 3 \t -- "$line")
    if test (count $columns) -lt 4
        printf 'Invalid queue record: %s\n' "$line" >&2
        continue
    end
    set -l owner $columns[3]
    if test -n "$selected_owner"; and test "$owner" != "$selected_owner"
        continue
    end
    switch $columns[2]
        case pending; set status_pending (math $status_pending + 1)
        case done; set status_done (math $status_done + 1)
        case failed; set status_failed (math $status_failed + 1)
    end
    show_job $columns[1] $columns[2] "$owner" "$columns[4]"
end < "$queue_file"

printf '\nSummary: %d pending, %d done, %d failed\n' \
    $status_pending $status_done $status_failed
