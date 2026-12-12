//! A text file in an encoding other than UTF-8 that is too large to be read whole. It is decoded
//! once, in pieces, into a temporary UTF-8 file, and the document keeps its text there, in the
//! same way as a UTF-8 file that stays in its own. Saving encodes the text back, in pieces, and
//! writes a fresh temporary UTF-8 copy for the document to read from afterwards.
//!
//! The temporary file belongs to the document: it is deleted when the document lets go of it,
//! and by the system if Loog is closed or stops before that.
use crate::domain::document::DiskState;
use crate::features::encoding::{self, StreamDecoder, TextFormat};
use crate::infrastructure::file_text::FileText;
use loog_editor_core::text::{FileIndex, IndexBuilder, PieceText};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// How much of the start of a file tells its encoding.
const SAMPLE_BYTES: usize = 1024 * 1024;
/// How much is decoded at once.
const PIECE_BYTES: usize = 4 * 1024 * 1024;
/// Blocks the opened text keeps in its cache, as for any file that stays in its file.
const CACHED_BLOCKS: usize = 8;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// The encoding of a large file that is not UTF-8, judged from its start.
pub(crate) fn detect(path: &Path) -> io::Result<TextFormat> {
    let mut sample = Vec::new();
    File::open(path)?
        .take(SAMPLE_BYTES as u64)
        .read_to_end(&mut sample)?;
    // A cut in the middle of a character is not a fault in the file.
    if let Err(error) = std::str::from_utf8(&sample)
        && error.error_len().is_none()
    {
        sample.truncate(error.valid_up_to());
    }
    let options = super::document_filesystem::options(path);
    encoding::decode(&sample, None, &options, usize::MAX)
        .map(|decoded| decoded.format)
        .map_err(invalid)
}

/// A temporary file to read and write, which goes away with its last handle.
fn temporary() -> io::Result<File> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "loog-text-{}-{}.utf8",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        const GENERIC_READ_WRITE: u32 = 0xC000_0000;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        const SHARE_ALL: u32 = 0x7;
        options
            .access_mode(GENERIC_READ_WRITE | DELETE)
            .share_mode(SHARE_ALL)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    }
    let file = options.open(&path)?;
    // Where a file cannot be deleted while open, it is already gone from its name.
    #[cfg(not(windows))]
    let _ = fs::remove_file(&path);
    Ok(file)
}

/// Opens `path`, a file in `format`, as text kept in a temporary UTF-8 file. The disk state is
/// that of `path`, so that a change to it is noticed as for any other file.
pub(crate) fn open(path: &Path, format: TextFormat) -> io::Result<(FileText, DiskState)> {
    let mut source = File::open(path)?;
    let meta = source.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut decoder = StreamDecoder::new(format).map_err(invalid)?;
    let utf8 = temporary()?;
    let mut builder = IndexBuilder::new();
    let mut out = BufWriter::new(&utf8);
    let mut piece = vec![0u8; PIECE_BYTES];
    let mut text = Vec::new();
    loop {
        let mut filled = 0;
        while filled < piece.len() {
            let read = source.read(&mut piece[filled..])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        let last = filled < piece.len();
        text.clear();
        decoder
            .push(&piece[..filled], last, &mut text)
            .map_err(invalid)?;
        builder.feed(&text);
        out.write_all(&text)?;
        if last {
            break;
        }
    }
    out.flush()?;
    drop(out);
    let index = builder.finish();
    let state = DiskState {
        modified_time: meta.modified().ok(),
        size: meta.len(),
        content_hash: 0,
        format,
    };
    Ok((FileText::from_file(utf8, index, CACHED_BLOCKS)?, state))
}

/// What `save` writes the text to: the file in its encoding, and a copy of the text as UTF-8.
struct Encoding<'a, W: Write> {
    target: W,
    utf8: BufWriter<&'a File>,
    format: TextFormat,
    /// The end of a character that the last write cut in two.
    pending: Vec<u8>,
    started: bool,
}

impl<W: Write> Encoding<'_, W> {
    fn begin(&mut self) -> io::Result<()> {
        if !self.started {
            self.started = true;
            self.target.write_all(encoding::signature(self.format))?;
        }
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        self.begin()?;
        if !self.pending.is_empty() {
            return Err(invalid("The text ends inside a character"));
        }
        self.target.flush()?;
        self.utf8.flush()
    }
}

impl<W: Write> Write for Encoding<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.begin()?;
        self.utf8.write_all(bytes)?;
        self.pending.extend_from_slice(bytes);
        let whole = match std::str::from_utf8(&self.pending) {
            Ok(_) => self.pending.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => return Err(invalid("The text is not valid UTF-8")),
        };
        let text =
            std::str::from_utf8(&self.pending[..whole]).map_err(|e| invalid(e.to_string()))?;
        let encoded = encoding::encode(text, TextFormat::new(self.format.charset, false))
            .map_err(io::Error::other)?;
        self.target.write_all(&encoded)?;
        self.pending.drain(..whole);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.target.flush()?;
        self.utf8.flush()
    }
}

/// Writes `pieces`, a text, to `path` in `format`, replacing it as any save does, and returns
/// the text to read from now on and the state of the file written.
pub(crate) fn save(
    path: &Path,
    pieces: &PieceText,
    format: TextFormat,
) -> io::Result<(FileText, DiskState)> {
    let utf8 = temporary()?;
    let mut index: Option<FileIndex> = None;
    super::document_filesystem::write_with(path, |file| {
        let mut writer = Encoding {
            target: BufWriter::new(file),
            utf8: BufWriter::new(&utf8),
            format,
            pending: Vec::new(),
            started: false,
        };
        index = Some(pieces.write_indexed(&mut writer)?);
        writer.finish()
    })?;
    let meta = fs::metadata(path)?;
    let state = DiskState {
        modified_time: meta.modified().ok(),
        size: meta.len(),
        content_hash: 0,
        format,
    };
    let index = index.ok_or_else(|| invalid("Nothing was written"))?;
    Ok((FileText::from_file(utf8, index, CACHED_BLOCKS)?, state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::encoding::Charset;
    use loog_editor_core::text::TextSource;
    use std::sync::Arc;

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "loog-transcoded-test-{}-{name}",
            std::process::id()
        ))
    }

    /// Lines of Chinese text, so that characters fall across every cut the code makes.
    fn text(lines: usize) -> String {
        (0..lines)
            .map(|line| {
                format!(
                    "第{line}行 数据，中文字符 abc {}\n",
                    "测试".repeat(line % 7)
                )
            })
            .collect()
    }

    fn read_all(file: &FileText) -> String {
        file.text(0..file.len())
    }

    #[test]
    fn a_gbk_file_opens_as_utf8_and_saves_back_in_gbk() {
        let format = TextFormat::new(Charset::Gbk, false);
        let original = text(300_000);
        let path = scratch("gbk.txt");
        fs::write(&path, encoding::encode(&original, format).unwrap()).unwrap();
        assert!(fs::metadata(&path).unwrap().len() as usize > PIECE_BYTES);

        let (file, state) = open(&path, format).unwrap();
        assert_eq!(state.format, format);
        assert_eq!(state.size, fs::metadata(&path).unwrap().len());
        assert_eq!(read_all(&file), original);

        // Saved without changes it is the same file, and the text read afterwards is the same.
        let pieces = PieceText::new(Arc::new(file));
        let (saved, after) = save(&path, &pieces, format).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            encoding::encode(&original, format).unwrap()
        );
        assert_eq!(after.size, fs::metadata(&path).unwrap().len());
        assert_eq!(read_all(&saved), original);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn utf16_with_a_byte_order_mark_keeps_it_and_text_not_in_the_encoding_is_refused() {
        let format = TextFormat::new(Charset::Utf16Le, true);
        let original = text(1_000);
        let path = scratch("utf16.txt");
        fs::write(&path, encoding::encode(&original, format).unwrap()).unwrap();
        assert_eq!(
            detect(&path).unwrap(),
            format,
            "the mark names the encoding"
        );
        let (file, state) = open(&path, format).unwrap();
        assert_eq!(read_all(&file), original);
        assert!(
            !TextSource::has_bom(&file),
            "the mark is not part of the text"
        );
        assert_eq!(state.format, format);
        let pieces = PieceText::new(Arc::new(file));
        save(&path, &pieces, format).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            encoding::encode(&original, format).unwrap()
        );

        // A text with a character the encoding cannot hold is not written, and the file stays.
        let gbk = TextFormat::new(Charset::Gbk, false);
        let emoji = scratch("emoji.txt");
        fs::write(&emoji, "ok \u{1F600}\n").unwrap();
        let piece = PieceText::new(Arc::new(FileText::open(&emoji).unwrap()));
        let before = fs::read(&path).unwrap();
        assert!(save(&path, &piece, gbk).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&emoji);
    }

    #[test]
    fn bytes_that_are_not_valid_in_the_encoding_are_an_error_not_replacement_characters() {
        let path = scratch("bad.txt");
        fs::write(&path, [b'a', 0x81, b'\n']).unwrap();
        let format = TextFormat::new(Charset::Gbk, false);
        assert!(open(&path, format).is_err());
        let _ = fs::remove_file(&path);
    }
}
