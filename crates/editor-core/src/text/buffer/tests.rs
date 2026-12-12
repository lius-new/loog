use super::*;
use crate::text::grapheme_width;

#[test]
fn medium_line_indexes_survive_edits_across_old_size_thresholds() {
    for count in [80, 130, 260, 820, 1030] {
        let mut buffer = TextBuffer::new("ab中e\u{301}\t".repeat(count));
        for insertion in ["x", "中", "\t", "e\u{301}", ""] {
            let start = buffer.offset_at_display_column(0, 95);
            let end = buffer.next_grapheme(start);
            buffer
                .apply_edits(vec![Edit::replace(start..end, insertion)])
                .unwrap();
            let fresh = TextBuffer::new(buffer.text().to_owned());
            assert_eq!(
                buffer.max_line_display_width(),
                fresh.max_line_display_width()
            );
            for column in (0..buffer.line_display_width(0)).step_by(37) {
                let offset = buffer.offset_at_display_column(0, column);
                assert_eq!(offset, fresh.offset_at_display_column(0, column));
                assert_eq!(buffer.display_column(offset), fresh.display_column(offset));
                assert_eq!(buffer.line_col(offset), fresh.line_col(offset));
            }
        }
    }
}

#[test]
fn grapheme_queries_step_over_clusters_and_crlf() {
    let buffer = TextBuffer::new("中e\u{301}👩‍💻\r\n尾");
    let mut offset = 0;
    let mut stops = Vec::new();
    while offset < buffer.len() {
        offset = buffer.next_grapheme(offset);
        stops.push(offset);
    }
    assert_eq!(stops, [3, 6, 17, 19, 22]);
    assert_eq!(buffer.prev_grapheme(19), 6 + 11);
    assert_eq!(buffer.prev_grapheme(17), 6);
    assert_eq!(buffer.grapheme_floor(4), 3);
    assert_eq!(buffer.grapheme_floor(18), 17, "between CR and LF");
    assert_eq!(buffer.grapheme_at(3), Some("e\u{301}"));
    assert_eq!(buffer.grapheme_at(22), None);
}

#[test]
fn line_queries_separate_content_from_line_breaks() {
    let buffer = TextBuffer::new("a\tb\r\n中文\nend");
    assert_eq!(buffer.line_count(), 3);
    assert_eq!(buffer.line_range(0), 0..3);
    assert_eq!(buffer.line_range_with_break(0), 0..5);
    assert_eq!(buffer.line(1), "中文");
    assert_eq!(buffer.line_of(4), 0);
    assert_eq!(buffer.line_col(8), (1, 1));
    assert_eq!(buffer.offset_at_char_column(1, 9), 11);
    assert_eq!(buffer.line_ending(), "\r\n");
    assert_eq!(TextBuffer::new("a\nb\r\n").line_ending(), "\n");
    assert_eq!(buffer.display_column(2), 4);
    assert_eq!(buffer.offset_at_display_column(0, 3), 1, "inside the tab");
    assert_eq!(buffer.offset_at_display_column(1, 3), 8, "inside 文");
    assert_eq!(buffer.max_line_display_width(), 5);
    assert_eq!(buffer.line(7), "end", "lines clamp to the last one");
    assert_eq!(
        buffer.display_column_range(0, 1, 3),
        Some(1..2),
        "the tab spans 1..4"
    );
    assert_eq!(
        buffer.display_column_range(1, 1, 3),
        Some(5..11),
        "both wide characters"
    );
    assert_eq!(buffer.display_column_range(1, 5, 9), None);
    assert_eq!(buffer.display_column_range(2, 1, 99), Some(13..15));
}

#[test]
fn long_line_index_preserves_unicode_tabs_and_character_offsets() {
    let line = "a\t中文e\u{301}👩‍💻😀Z".repeat(1800);
    let text = format!("prefix\r\n{line}\r\nlast");
    let buffer = TextBuffer::new(text);
    let base = buffer.line_start(1);
    let mut column = 0;
    let mut chars = 0;
    for (i, (byte, grapheme)) in line.grapheme_indices(true).enumerate() {
        if i % 97 == 0 {
            assert_eq!(buffer.line_col(base + byte), (1, chars));
            assert_eq!(buffer.offset_at_char_column(1, chars), base + byte);
            assert_eq!(buffer.display_column(base + byte), column);
            assert_eq!(buffer.offset_at_display_column(1, column), base + byte);
            let range = buffer.display_column_range(1, column, column + 12).unwrap();
            assert_eq!(range.start, base + byte);
            assert!(buffer.is_grapheme_boundary(range.end));
            assert!(range.end - range.start < 128);
        }
        column += grapheme_width(grapheme, column);
        chars += grapheme.chars().count();
    }
    assert_eq!(buffer.line_display_width(1), column);
    assert_eq!(buffer.line_col(buffer.line_end(1)), (1, chars));
}

#[test]
fn editing_long_lines_keeps_position_indexes_and_max_width_correct() {
    let mut buffer = TextBuffer::new(format!(
        "{}\nshort\n{}",
        "a中\t".repeat(3000),
        "z".repeat(5000)
    ));
    for step in 0..3 {
        let at = buffer.grapheme_floor(256);
        let edit = match step {
            0 => Edit::replace(at..buffer.next_grapheme(at), "😀\n"),
            1 => Edit::replace(0..buffer.grapheme_floor(10), "head"),
            _ => {
                let at = buffer.grapheme_floor(100);
                Edit::replace(at..at, "\t中文")
            }
        };
        buffer.apply_edits(vec![edit]).unwrap();
        let rebuilt = TextBuffer::new(buffer.text().to_owned());
        assert_eq!(buffer.line_count(), rebuilt.line_count());
        assert_eq!(
            buffer.max_line_display_width(),
            rebuilt.max_line_display_width()
        );
        for line in 0..buffer.line_count() {
            assert_eq!(buffer.line(line), rebuilt.line(line));
            assert_eq!(
                buffer.line_display_width(line),
                rebuilt.line_display_width(line)
            );
            for column in [0, 128, 257, 1000, 4999, 10000] {
                assert_eq!(
                    buffer.offset_at_display_column(line, column),
                    rebuilt.offset_at_display_column(line, column)
                );
                assert_eq!(
                    buffer.offset_at_char_column(line, column),
                    rebuilt.offset_at_char_column(line, column)
                );
            }
        }
    }
}

#[test]
fn incremental_long_line_edits_match_full_unicode_queries() {
    let mut buffer = TextBuffer::new("a中文e\u{301}😀XYZ".repeat(3000));
    let pieces = ["x", "中文", "\t", "😀", "\u{301}", "", "e\u{301}", "👩‍💻"];
    let mut seed = 42u64;
    for i in 0..60 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let at = if i % 10 == 0 {
            buffer.len()
        } else {
            buffer.grapheme_floor((seed as usize) % buffer.len())
        };
        let end = if i % 3 == 0 {
            buffer.next_grapheme(at)
        } else {
            at
        };
        buffer
            .apply_edits(vec![Edit::replace(at..end, pieces[i % pieces.len()])])
            .unwrap();
        let rebuilt = TextBuffer::new(buffer.text().to_owned());
        assert_eq!(
            buffer.max_line_display_width(),
            rebuilt.max_line_display_width()
        );
        for offset in [at, end.min(buffer.len()), buffer.len() / 2, buffer.len()] {
            let offset = buffer.grapheme_floor(offset);
            assert_eq!(buffer.line_col(offset), rebuilt.line_col(offset));
            assert_eq!(
                buffer.display_column(offset),
                rebuilt.display_column(offset)
            );
        }
        for column in [
            0,
            255,
            256,
            257,
            1000,
            10000,
            buffer.line_display_width(0).saturating_sub(1),
        ] {
            assert_eq!(
                buffer.offset_at_display_column(0, column),
                rebuilt.offset_at_display_column(0, column)
            );
            assert_eq!(
                buffer.display_column_range(0, column, column + 64),
                rebuilt.display_column_range(0, column, column + 64)
            );
        }
    }
}

#[test]
fn invalid_edits_change_nothing_and_valid_batches_apply_once() {
    let mut buffer = TextBuffer::new("one two three");
    assert!(
        buffer
            .apply_edits(vec![Edit::insert(0, "x"), Edit::delete(2..20)])
            .is_err()
    );
    assert_eq!((buffer.text(), buffer.version()), ("one two three", 0));
    let changes = buffer
        .apply_edits(vec![Edit::replace(8..13, "3"), Edit::replace(0..3, "1")])
        .unwrap();
    assert_eq!(buffer.text(), "1 two 3");
    assert_eq!(buffer.version(), 1);
    assert_eq!(changes.changes().len(), 2);
    assert_eq!(buffer.line_count(), 1);
}

#[test]
fn word_queries_stay_within_unicode_word_boundaries() {
    let buffer = TextBuffer::new("hello  world!\nnext");
    assert_eq!(buffer.word_range(2), 0..5);
    assert_eq!(buffer.word_range(6), 5..7);
    assert_eq!(buffer.word_range(15), 14..18);
    let repeated = TextBuffer::new("foo foobar foo\nfoo");
    assert_eq!(
        repeated.other_occurrences(0..3, 0..2),
        [11..14, 15..18],
        "a whole word skips foobar"
    );
    assert_eq!(
        repeated.other_occurrences(0..2, 0..2),
        [4..6, 11..13, 15..17],
        "a fragment matches inside words"
    );
    assert!(repeated.other_occurrences(3..4, 0..2).is_empty(), "blank");
    assert!(repeated.other_occurrences(0..3, 0..0).is_empty());
    let path = TextBuffer::new("a_b.rs(x)");
    assert_eq!(path.word_range(1), 0..3, "underscores stay in the word");
    assert_eq!(path.word_range(3), 3..4, "the dot alone");
    assert_eq!(path.word_range(5), 4..6, "the extension alone");
    assert_eq!(path.word_range(6), 6..7, "a bracket alone");
    assert_eq!(path.word_range(7), 7..8);
    assert_eq!(buffer.word_right(0), 7, "a word and the spaces after it");
    assert_eq!(buffer.word_right(5), 7, "leading spaces only");
    assert_eq!(buffer.word_left(13), 12);
    assert_eq!(buffer.word_left(14), 12);
}

#[test]
fn clones_share_text_until_one_of_them_changes() {
    let mut buffer = TextBuffer::new("shared");
    let snapshot = buffer.clone();
    assert!(Arc::ptr_eq(&buffer.text, &snapshot.text));
    buffer.apply_edits(vec![Edit::insert(0, ">")]).unwrap();
    assert_eq!((buffer.text(), snapshot.text()), (">shared", "shared"));
}

#[test]
fn shared_single_and_batch_edits_preserve_source_and_revision_provenance() {
    for edits in [
        vec![Edit::insert(0, "中")],
        vec![Edit::replace(0..3, "begin"), Edit::replace(8..13, "尾\n")],
        vec![Edit::delete(0..3), Edit::delete(8..13)],
    ] {
        let mut buffer = TextBuffer::new("one two three");
        let saved = buffer.text_snapshot();
        let identity = buffer.snapshot_identity();
        let mut expected = saved.as_str().to_owned();
        let changes = apply(&mut expected, edits.clone());
        let applied = buffer.apply_edits(edits).unwrap();
        assert_eq!(buffer.text(), expected);
        assert_eq!(saved.as_str(), "one two three");
        assert_eq!(applied, changes);
        let revisions = buffer.revisions_since(0, identity).unwrap();
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].after_snapshot, buffer.snapshot_identity());
        assert_eq!(buffer.line_count(), TextBuffer::new(expected).line_count());
    }
}

#[test]
fn history_forks_preserve_independent_undo_and_redo() {
    let mut original = TextBuffer::new("base");
    let mut selection = Selection::caret(0);
    super::super::editor::EditorMut::new(&mut original, &mut selection, vec![])
        .replace(0..4, "first", super::super::history::EditKind::Other)
        .unwrap();
    let mut fork = original.clone();
    let mut fork_selection = selection;
    let mut editor = super::super::editor::EditorMut::new(&mut fork, &mut fork_selection, vec![]);
    editor
        .replace(0..5, "branch", super::super::history::EditKind::Other)
        .unwrap();
    editor.undo();
    assert_eq!(editor.text(), "first");
    editor.undo();
    assert_eq!(editor.text(), "base");
    editor.redo();
    assert_eq!(editor.text(), "first");
    assert_eq!(original.text(), "first");
    let mut editor = super::super::editor::EditorMut::new(&mut original, &mut selection, vec![]);
    editor.undo();
    assert_eq!(editor.text(), "base");
    editor.redo();
    assert_eq!(editor.text(), "first");
}

#[test]
fn bounded_batch_edits_keep_storage_and_replay_with_exact_provenance() {
    let mut text = String::from("ab中文\r\ncdtail");
    text.reserve(64);
    let mut buffer = TextBuffer::new(text);
    let mut selection = Selection::caret(0);
    let storage = buffer.text().as_ptr();
    let mut editor = super::super::editor::EditorMut::new(&mut buffer, &mut selection, vec![]);
    let changes = editor
        .edit(
            super::super::history::EditKind::Other,
            vec![
                Edit::replace(0..2, "AB"),
                Edit::replace(2..8, "世界"),
                Edit::replace(10..12, "CD"),
            ],
            |_, _| Selection::caret(0),
        )
        .unwrap();
    assert_eq!(editor.text(), "AB世界\r\nCDtail");
    assert_eq!(editor.text().as_ptr(), storage);
    assert_eq!(
        changes
            .changes()
            .iter()
            .map(|c| c.new_start)
            .collect::<Vec<_>>(),
        [0, 2, 10]
    );
    editor.undo();
    assert_eq!(editor.text(), "ab中文\r\ncdtail");
    editor.redo();
    assert_eq!(editor.text(), "AB世界\r\nCDtail");
    let changes = editor
        .edit(
            super::super::history::EditKind::Other,
            vec![Edit::insert(0, "前"), Edit::insert(16, "后")],
            |_, _| Selection::caret(0),
        )
        .unwrap();
    assert_eq!(editor.text(), "前AB世界\r\nCDtail后");
    assert_eq!(editor.text().as_ptr(), storage);
    assert_eq!(changes.changes()[1].new_start, 19);
    editor.undo();
    assert_eq!(editor.text(), "AB世界\r\nCDtail");
}

#[test]
fn an_edit_that_removes_more_than_undo_can_keep_is_applied_and_drops_the_history() {
    use super::super::editor::EditorMut;
    use super::super::history::EditKind;
    use super::super::source::MemorySource;
    let size = super::super::pieces::MAX_REMOVED + 4096;
    let mut bytes = vec![b'a'; size];
    bytes.push(b'\n');
    let mut buffer = TextBuffer::from_source(std::sync::Arc::new(MemorySource::new(bytes)));
    let mut selection = Selection::caret(0);
    let mut editor = EditorMut::new(&mut buffer, &mut selection, vec![]);
    editor.replace(0..1, "b", EditKind::Other).unwrap();
    assert!(editor.can_undo());
    let changes = editor.replace(1..size, "", EditKind::Other).unwrap();
    assert!(!changes.undoable(), "the removed text was not kept");
    assert_eq!(
        editor.len(),
        2,
        "the edit was applied: 'b' and the line break"
    );
    assert!(
        !editor.can_undo(),
        "the steps before it could not be undone any more"
    );
    editor.replace(1..1, "c", EditKind::Other).unwrap();
    assert!(editor.can_undo(), "later edits are undone as before");
    editor.undo();
    assert_eq!(editor.len(), 2);
}

#[test]
fn a_word_in_a_long_line_is_the_same_whether_cut_from_the_line_start_or_near_the_caret() {
    // Words, numbers, punctuation, wide and combining characters, and runs of spaces and tabs,
    // so that the cuts near a caret meet every kind of boundary.
    let pieces = [
        "alpha",
        " ",
        "  ",
        "\t",
        "beta_2",
        "3.14",
        "a.rs",
        "it's",
        "中文",
        "e\u{301}x",
        "😀",
        "-",
        "(",
        ")",
        "ÀÉ",
        "x y",
        ",",
        "0x1F",
        "\u{301}",
        "\u{200d}",
        "\u{0e31}",
        "\t中",
        "\u{3000}",
    ];
    let mut text = String::new();
    let mut at = 0usize;
    while text.len() < 20_000 {
        at = (at * 7 + 3) % pieces.len();
        text.push_str(pieces[at]);
    }
    text.push('\n');
    let buffer = TextBuffer::new(text.clone());
    let end = text.len() - 1;
    let line = 0..text.len();
    let mut checked = 0;
    for offset in (0..end).filter(|offset| text.is_char_boundary(*offset)) {
        let offset = buffer.grapheme_floor(offset);
        let near = buffer.word_range(offset);
        let from_start = buffer.word_range_cut_from(offset, line.start, line.end);
        assert_eq!(near, from_start, "word at {offset}");
        checked += 1;
    }
    assert!(checked > 8_000);
}
