//! The index must answer exactly as the per-row vectors it replaced did. Those are kept here, as
//! they were, and compared with it on generated diffs of every shape: runs of context, blocks that
//! only add or only delete, blocks whose additions and deletions are interleaved, and hunk headers.

use super::*;

// ---- The previous implementation, as the reference ----------------------------------------

fn oracle_split_rows(rows: &[DiffRow]) -> Vec<SplitDiffRow> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        match rows[index].kind {
            DiffRowKind::Context => {
                let row = &rows[index];
                result.push(SplitDiffRow {
                    old_line: row.old_line,
                    old_text: Some(row.text.clone()),
                    new_line: row.new_line,
                    new_text: Some(row.text.clone()),
                    hunk: None,
                    changed: false,
                });
                index += 1;
            }
            DiffRowKind::Hunk => {
                result.push(SplitDiffRow {
                    old_line: None,
                    old_text: None,
                    new_line: None,
                    new_text: None,
                    hunk: Some(rows[index].text.to_string()),
                    changed: false,
                });
                index += 1;
            }
            DiffRowKind::Addition | DiffRowKind::Deletion => {
                let block_start = index;
                while index < rows.len()
                    && matches!(
                        rows[index].kind,
                        DiffRowKind::Addition | DiffRowKind::Deletion
                    )
                {
                    index += 1;
                }
                let block = &rows[block_start..index];
                let deletions = block
                    .iter()
                    .filter(|row| row.kind == DiffRowKind::Deletion)
                    .collect::<Vec<_>>();
                let additions = block
                    .iter()
                    .filter(|row| row.kind == DiffRowKind::Addition)
                    .collect::<Vec<_>>();
                for offset in 0..deletions.len().max(additions.len()) {
                    let old = deletions.get(offset).copied();
                    let new = additions.get(offset).copied();
                    result.push(SplitDiffRow {
                        old_line: old.and_then(|row| row.old_line),
                        old_text: old.map(|row| row.text.clone()),
                        new_line: new.and_then(|row| row.new_line),
                        new_text: new.map(|row| row.text.clone()),
                        hunk: None,
                        changed: true,
                    });
                }
            }
        }
    }
    result
}

/// The change blocks of `rows`, in the order `change_starts` lists them.
fn oracle_blocks(rows: &[DiffRow]) -> Vec<ChangeBlock> {
    let mut blocks = Vec::new();
    let (mut last_old, mut last_new) = (0, 0);
    let mut index = 0;
    while index < rows.len() {
        let row = &rows[index];
        if !matches!(row.kind, DiffRowKind::Addition | DiffRowKind::Deletion) {
            last_old = row.old_line.unwrap_or(last_old);
            last_new = row.new_line.unwrap_or(last_new);
            index += 1;
            continue;
        }
        let mut block = ChangeBlock {
            old_start: last_old,
            old_lines: 0,
            new_start: last_new,
            new_lines: 0,
        };
        while let Some(row) = rows
            .get(index)
            .filter(|row| matches!(row.kind, DiffRowKind::Addition | DiffRowKind::Deletion))
        {
            if let Some(line) = row.old_line {
                if block.old_lines == 0 {
                    block.old_start = line;
                }
                block.old_lines += 1;
                last_old = line;
            }
            if let Some(line) = row.new_line {
                if block.new_lines == 0 {
                    block.new_start = line;
                }
                block.new_lines += 1;
                last_new = line;
            }
            index += 1;
        }
        blocks.push(block);
    }
    blocks
}

type Input = (DiffRowKind, String, Option<usize>, Option<usize>);
type OracleProjection = ([Vec<usize>; 2], [Vec<usize>; 2], Vec<Range<usize>>);

/// The old projection: for each side, the shared rows with text, and the running count of them.
fn oracle_projection(rows: &[SplitDiffRow]) -> OracleProjection {
    let mut present: [Vec<usize>; 2] = Default::default();
    let mut prefix = [vec![0], vec![0]];
    let mut changes: Vec<Range<usize>> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        for (side, has) in [row.old_text.is_some(), row.new_text.is_some()]
            .into_iter()
            .enumerate()
        {
            if has || row.hunk.is_some() {
                present[side].push(index);
            }
            prefix[side].push(present[side].len());
        }
        if row.changed {
            if let Some(last) = changes.last_mut().filter(|last| last.end == index) {
                last.end += 1;
            } else {
                changes.push(index..index + 1);
            }
        }
    }
    (present, prefix, changes)
}

fn oracle_split_marks(rows: &[SplitDiffRow]) -> Vec<(usize, usize, LineChange)> {
    let mut marks: Vec<(usize, usize, LineChange)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if !row.changed {
            continue;
        }
        let change = match (row.old_text.is_some(), row.new_text.is_some()) {
            (true, true) => LineChange::Modified,
            (false, true) => LineChange::Added,
            (true, false) => LineChange::Deleted,
            (false, false) => continue,
        };
        match marks.last_mut() {
            Some((first, lines, previous)) if *previous == change && *first + *lines == index => {
                *lines += 1;
            }
            _ => marks.push((index, 1, change)),
        }
    }
    marks
}

fn oracle_inline_marks(rows: &[DiffRow]) -> Vec<(usize, usize, LineChange)> {
    let mut marks: Vec<(usize, usize, LineChange)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let change = match row.kind {
            DiffRowKind::Addition => LineChange::Added,
            DiffRowKind::Deletion => LineChange::Deleted,
            _ => continue,
        };
        match marks.last_mut() {
            Some((first, lines, previous)) if *previous == change && *first + *lines == index => {
                *lines += 1;
            }
            _ => marks.push((index, 1, change)),
        }
    }
    marks
}

fn oracle_starts(changed: impl Fn(usize) -> bool, len: usize) -> Vec<usize> {
    (0..len)
        .filter(|&index| changed(index) && (index == 0 || !changed(index - 1)))
        .collect()
}

// ---- Generated diffs ------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, bound: u64) -> usize {
        (self.next() % bound) as usize
    }
}

/// Rows numbered as `push_hunk_rows` numbers them.
fn generate(seed: u64) -> Vec<Input> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut rows: Vec<Input> = Vec::new();
    let mut counter = 0;
    let mut text = |kind: &str, rng: &mut Rng| {
        counter += 1;
        match rng.below(6) {
            0 => String::new(),
            1 => format!("{kind} {counter} 中文\t{}", "x".repeat(rng.below(40))),
            _ => format!("{kind} {counter}"),
        }
    };
    if rng.below(5) == 0 {
        rows.push((DiffRowKind::Hunk, "mode change".into(), None, None));
    }
    for hunk in 0..=rng.below(4) {
        let (mut old, mut new) = (1 + rng.below(30), 1 + rng.below(30));
        if hunk > 0 || old > 1 || new > 1 {
            rows.push((
                DiffRowKind::Hunk,
                format!("@@ -{old} +{new} @@"),
                None,
                None,
            ));
        }
        for _ in 0..rng.below(7) {
            if rng.below(3) == 0 {
                for _ in 0..rng.below(5) {
                    rows.push((
                        DiffRowKind::Context,
                        text("ctx", &mut rng),
                        Some(old),
                        Some(new),
                    ));
                    old += 1;
                    new += 1;
                }
                continue;
            }
            let (deletions, additions) = (rng.below(7), rng.below(7));
            let mut kinds: Vec<bool> = (0..deletions)
                .map(|_| true)
                .chain((0..additions).map(|_| false))
                .collect();
            match rng.below(3) {
                // Additions first, then deletions.
                0 => kinds.reverse(),
                // Interleaved.
                1 => {
                    for index in (1..kinds.len()).rev() {
                        kinds.swap(index, rng.below(index as u64 + 1));
                    }
                }
                _ => {}
            }
            for deletion in kinds {
                if deletion {
                    rows.push((
                        DiffRowKind::Deletion,
                        text("del", &mut rng),
                        Some(old),
                        None,
                    ));
                    old += 1;
                } else {
                    rows.push((
                        DiffRowKind::Addition,
                        text("add", &mut rng),
                        None,
                        Some(new),
                    ));
                    new += 1;
                }
            }
        }
    }
    rows
}

fn reference(inputs: &[Input]) -> Vec<DiffRow> {
    inputs
        .iter()
        .map(|(kind, text, old_line, new_line)| DiffRow {
            old_line: *old_line,
            new_line: *new_line,
            text: text.as_str().into(),
            kind: *kind,
        })
        .collect()
}

// ---- Stores ---------------------------------------------------------------------------------

/// A store that is not the builder's own memory, to exercise the switch to a spool.
struct VecSpool(Vec<u8>);

impl SpoolWriter for VecSpool {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
    fn finish(self: Box<Self>, index: FileIndex) -> io::Result<Arc<dyn TextSource>> {
        assert_eq!(
            index.len(),
            self.0.len(),
            "the index describes the bytes written"
        );
        Ok(Arc::new(MemorySource::new(self.0)))
    }
}

fn vec_spool() -> io::Result<Box<dyn SpoolWriter>> {
    Ok(Box::new(VecSpool(Vec::new())))
}

fn no_spool() -> io::Result<Box<dyn SpoolWriter>> {
    Err(io::Error::other("no space"))
}

fn build(inputs: &[Input], limit: usize, spool: Option<SpoolFactory>) -> (DiffRows, Stats) {
    let mut builder = RowsBuilder::with_spool(limit, spool);
    for (kind, text, old, new) in inputs {
        builder.push(*kind, text, *old, *new);
    }
    builder.finish()
}

fn assert_same(inputs: &[Input], rows: &DiffRows, stats: &Stats, context: &str) {
    let expected = reference(inputs);
    let split = oracle_split_rows(&expected);
    assert_eq!(rows.len(), expected.len(), "{context}: row count");
    assert_eq!(rows.iter().collect::<Vec<_>>(), expected, "{context}: rows");
    for (index, row) in expected.iter().enumerate() {
        assert_eq!(
            rows.get(index).as_ref(),
            Some(row),
            "{context}: row {index}"
        );
    }
    assert_eq!(rows.get(expected.len()), None, "{context}: past the end");
    let len = expected.len();
    for (from, to) in [
        (0, len),
        (len / 3, len / 2 + 1),
        (len.saturating_sub(2), len + 5),
    ] {
        assert_eq!(
            rows.range(from..to),
            expected[from.min(len)..to.min(len)],
            "{context}: range {from}..{to}"
        );
    }

    assert_eq!(rows.split().len(), split.len(), "{context}: split count");
    for (index, row) in split.iter().enumerate() {
        assert_eq!(
            rows.split().get(index).as_ref(),
            Some(row),
            "{context}: split {index}"
        );
    }
    assert_eq!(rows.split().get(split.len()), None);

    let (present, prefix, changes) = oracle_projection(&split);
    assert_eq!(stats.changes, changes, "{context}: change ranges");
    for side in 0..2 {
        assert_eq!(
            rows.side_len(side),
            present[side].len(),
            "{context}: side {side} length"
        );
        for (compact, shared) in present[side].iter().enumerate() {
            assert_eq!(
                rows.shared_row(side, compact),
                Some(*shared),
                "{context}: side {side} row {compact}"
            );
        }
        assert_eq!(rows.shared_row(side, present[side].len()), None);
        for step in 0..=split.len() * 4 {
            let at = step as f32 / 4.0;
            let end = split.len();
            let clamped = at.clamp(0.0, end as f32);
            let index = (clamped.floor() as usize).min(end);
            let next = (index + 1).min(end);
            let want = prefix[side][index] as f32
                + (prefix[side][next] - prefix[side][index]) as f32 * clamped.fract();
            assert_eq!(
                rows.position(side, at),
                want,
                "{context}: position {at} side {side}"
            );
        }
    }

    assert_eq!(stats.blocks, oracle_blocks(&expected), "{context}: blocks");
    assert_eq!(
        stats.inline_marks,
        oracle_inline_marks(&expected),
        "{context}: inline marks"
    );
    assert_eq!(
        stats.split_marks,
        oracle_split_marks(&split),
        "{context}: split marks"
    );
    let changed = |row: &DiffRow| matches!(row.kind, DiffRowKind::Addition | DiffRowKind::Deletion);
    assert_eq!(
        stats.inline_starts,
        oracle_starts(|index| changed(&expected[index]), expected.len()),
        "{context}: inline starts"
    );
    assert_eq!(
        stats.split_starts,
        oracle_starts(|index| split[index].changed, split.len()),
        "{context}: split starts"
    );
    assert_eq!(
        stats.additions,
        expected
            .iter()
            .filter(|row| row.kind == DiffRowKind::Addition)
            .count()
    );
    assert_eq!(
        stats.deletions,
        expected
            .iter()
            .filter(|row| row.kind == DiffRowKind::Deletion)
            .count()
    );
    let width = |row: &&DiffRow| display_width(&row.text);
    assert_eq!(
        stats.longest_inline,
        expected.iter().map(|r| width(&r)).max().unwrap_or(0)
    );
    assert_eq!(
        stats.longest_split,
        expected
            .iter()
            .filter(|row| row.kind != DiffRowKind::Hunk)
            .map(|r| width(&r))
            .max()
            .unwrap_or(0)
    );
}

#[test]
fn the_index_answers_like_the_per_row_vectors_it_replaced() {
    for seed in 0..300 {
        let inputs = generate(seed);
        for (name, limit, spool) in [
            ("memory", usize::MAX, None),
            ("spooled", 0, Some(vec_spool as SpoolFactory)),
            ("spool refused", 0, Some(no_spool as SpoolFactory)),
        ] {
            let (rows, stats) = build(&inputs, limit, spool);
            assert_same(&inputs, &rows, &stats, &format!("seed {seed}, {name}"));
        }
    }
}

#[test]
fn text_moves_to_the_spool_only_once_it_is_large() {
    let inputs: Vec<Input> = (1..=200)
        .map(|n| {
            (
                DiffRowKind::Addition,
                format!("line {n} {}", "x".repeat(50)),
                None,
                Some(n),
            )
        })
        .collect();
    let (small, _) = build(&inputs[..3], 4096, Some(vec_spool));
    assert_eq!(small.len(), 3);
    let (large, stats) = build(&inputs, 4096, Some(vec_spool));
    assert_eq!(large.len(), 200);
    assert_eq!(stats.additions, 200);
    assert_eq!(
        large.get(199).unwrap().text.as_ref(),
        format!("line 200 {}", "x".repeat(50))
    );
}

#[test]
fn a_row_that_starts_with_a_byte_order_mark_keeps_it() {
    let inputs = vec![(
        DiffRowKind::Context,
        "\u{feff}first".to_owned(),
        Some(1),
        Some(1),
    )];
    let (rows, _) = build(&inputs, usize::MAX, None);
    assert_eq!(rows.get(0).unwrap().text.as_ref(), "\u{feff}first");
    let (rows, _) = build(&inputs, 0, Some(vec_spool));
    assert_eq!(rows.get(0).unwrap().text.as_ref(), "\u{feff}first");
}

#[test]
fn what_stays_in_memory_follows_the_change_blocks_and_not_the_lines() {
    // One block of a million additions and deletions is one unit and two parts.
    let mut builder = RowsBuilder::with_spool(usize::MAX, None);
    for n in 1..=50_000 {
        builder.push(DiffRowKind::Deletion, "old", Some(n), None);
    }
    for n in 1..=50_000 {
        builder.push(DiffRowKind::Addition, "new", None, Some(n));
    }
    let (rows, stats) = builder.finish();
    assert_eq!(rows.inner.units.len(), 1);
    assert_eq!(rows.inner.parts.len(), 2);
    assert_eq!(stats.blocks.len(), 1);
    assert_eq!(rows.split().len(), 50_000);
    assert_eq!(rows.split().get(49_999).unwrap().old_line, Some(50_000));
    assert_eq!(rows.get(99_999).unwrap().new_line, Some(50_000));
}
