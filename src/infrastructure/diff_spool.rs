//! Where the text of a large diff lives while it is open: an anonymous file in the application's
//! `cache` folder of the per-user data directory, read back by ranges through a small cache. The diff then costs the process its index, not its text.
//!
//! The file has no name to leave behind: on Windows it is deleted when its last handle closes,
//! which the system also does when the process dies; elsewhere it is unlinked at once.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use loog_editor_core::text::{FileIndex, TextSource};

use crate::features::git::diff_rows::{SpoolWriter, install_spool};
use crate::infrastructure::file_text::FileText;

/// A diff is read where the viewport is, in order, so a couple of blocks are all it needs.
const CACHED_BLOCKS: usize = 2;

/// Makes diffs that outgrow memory go to temporary files.
pub fn install() {
    install_spool(|| Ok(Box::new(FileSpool::create(&spool_path()?)?)));
}

struct FileSpool {
    file: BufWriter<File>,
}

impl FileSpool {
    fn create(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: BufWriter::with_capacity(64 * 1024, anonymous_file(path)?),
        })
    }
}

impl SpoolWriter for FileSpool {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)
    }

    fn finish(self: Box<Self>, index: FileIndex) -> io::Result<Arc<dyn TextSource>> {
        let file = self.file.into_inner().map_err(|error| error.into_error())?;
        Ok(Arc::new(FileText::from_file(file, index, CACHED_BLOCKS)?))
    }
}

/// The application's own cache directory, or the system temporary one where there is none.
fn spool_directory() -> PathBuf {
    crate::infrastructure::language_packs::user_resource_directory("cache")
        .unwrap_or_else(std::env::temp_dir)
        .join("diff-spool")
}

fn spool_path() -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let directory = spool_directory();
    std::fs::create_dir_all(&directory)?;
    Ok(directory.join(format!(
        "{}-{}.spool",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )))
}

fn anonymous_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_DELETE_ON_CLOSE, sharing read, write and delete with the one handle.
        options.share_mode(0x7).custom_flags(0x0400_0000);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    std::fs::remove_file(path)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use loog_editor_core::text::IndexBuilder;

    #[test]
    fn a_large_diff_reads_back_from_its_file_and_leaves_none_behind() {
        let path = spool_path().unwrap();
        let mut spool = Box::new(FileSpool::create(&path).unwrap());
        let mut index = IndexBuilder::new();
        for n in 1..=20_000 {
            let line = format!("line {n} ünï中\n");
            spool.write_all(line.as_bytes()).unwrap();
            index.feed(line.as_bytes());
        }
        let source = spool.finish(index.finish()).unwrap();
        #[cfg(unix)]
        assert!(
            !path.exists(),
            "the file is unlinked while the diff is open"
        );
        for n in [1, 7_778, 20_000] {
            let line = source
                .read(source.line_start(n - 1)..source.line_start(n))
                .unwrap();
            assert_eq!(line, format!("line {n} ünï中\n").as_bytes());
        }
        drop(source);
        assert!(!path.exists(), "the file goes with the diff");
    }
}

#[cfg(all(test, windows))]
mod memory_tests {
    use super::*;
    use crate::features::git::{DiffTarget, diff::parse_unified, diff_document::DiffDocument};

    fn heap_allocated() -> usize {
        use windows_sys::Win32::System::Memory::{GetProcessHeaps, HEAP_SUMMARY, HeapSummary};
        let mut allocated = 0;
        unsafe {
            let mut heaps =
                vec![std::ptr::null_mut(); GetProcessHeaps(0, std::ptr::null_mut()) as usize];
            let count = GetProcessHeaps(heaps.len() as u32, heaps.as_mut_ptr()) as usize;
            for heap in heaps.into_iter().take(count) {
                let mut summary = HEAP_SUMMARY {
                    cb: std::mem::size_of::<HEAP_SUMMARY>() as u32,
                    ..Default::default()
                };
                if HeapSummary(heap, 0, &mut summary) != 0 {
                    allocated += summary.cbAllocated;
                }
            }
        }
        allocated
    }

    fn raw(file: usize, lines: usize) -> String {
        let mut text = format!(
            "diff --git a/f{file}.txt b/f{file}.txt\n--- a/f{file}.txt\n+++ b/f{file}.txt\n@@ -1,{lines} +1,{lines} @@\n"
        );
        for sign in ['-', '+'] {
            for row in 0..lines {
                text.push_str(&format!(
                    "{sign}row-{row:06}|file-{file:02}|{}\n",
                    "synthetic-data-".repeat(4)
                ));
            }
        }
        text
    }

    /// What 24 open documents of `lines` changed lines each keep in the heap, once the input is gone.
    fn retained(lines: usize) -> usize {
        install();
        let before = heap_allocated();
        let texts: Vec<String> = (0..24).map(|file| raw(file, lines)).collect();
        let diffs: Vec<_> = texts
            .iter()
            .map(|text| parse_unified(text).unwrap())
            .collect();
        drop(texts);
        let documents: Vec<DiffDocument> = diffs
            .into_iter()
            .map(|diff| {
                DiffDocument::from_unified(
                    "r".into(),
                    "f".into(),
                    DiffTarget::IndexToWorktree,
                    diff,
                )
            })
            .collect();
        let after = heap_allocated();
        // Rows still read back after the input was dropped.
        assert!(documents.iter().all(|d| d.rows.len() == lines * 2));
        std::hint::black_box(&documents);
        after.saturating_sub(before)
    }

    #[test]
    fn opening_a_huge_diff_does_not_grow_the_heap_with_its_size() {
        const CHILD: &str = "LOOG_DIFF_SPOOL_MEMORY_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            // Windows heap counters include allocations by all test threads.
            let test_name = concat!(
                module_path!(),
                "::opening_a_huge_diff_does_not_grow_the_heap_with_its_size"
            )
            .split_once("::")
            .unwrap()
            .1;
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .env(CHILD, "1")
                .args(["--exact", test_name, "--nocapture"])
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{stderr}"
            );
            return;
        }
        let small = retained(4_000);
        let large = retained(36_000);
        let mib = |bytes: usize| bytes as f64 / 1048576.0;
        eprintln!("small {:.1} MiB, large {:.1} MiB", mib(small), mib(large));
        assert!(
            large < 8 << 20,
            "the large diff keeps {:.1} MiB",
            mib(large)
        );
        assert!(
            large.abs_diff(small) < 2 << 20,
            "heap grew with size: {:.1} vs {:.1} MiB",
            mib(small),
            mib(large)
        );
    }
}
