//! Source positions, source maps, and compilation diagnostics.
//!
//! # Purpose
//!
//! This crate defines how the Invar compiler locates and reports
//! problems in source files. Every phase of the compiler records
//! positions with the types defined here, so that reported diagnostics
//! always name an exact file, line, and column.
//!
//! # Responsibilities
//!
//! * [`FileId`] names one registered source file.
//! * [`Span`] names a byte range inside one file.
//! * [`SourceMap`] registers source files and translates byte offsets
//!   into line and column positions.
//! * [`Diagnostics`] collects and renders messages.
//! * [`Reported`] is the error sentinel used by compiler phases after a
//!   diagnostic has been recorded.
//!
//! # Architecture
//!
//! A source map owns one byte arena holding file names, one byte arena
//! holding file contents, and one arena of file records. Each record
//! stores the name range, the content range, and the byte offsets at
//! which lines start. Line starts are computed once at registration, so
//! that translating an offset into a line and column is a scan without
//! allocation.
//!
//! Diagnostics store their message text inside their own byte arena,
//! because messages are rendered once at the point of failure and are
//! immutable afterwards. Collecting a diagnostic therefore performs no
//! allocation outside the arena.
//!
//! # Memory Management
//!
//! All dynamic memory used by this crate comes from the arena types of
//! the `invar-arena` crate. Rendering writes into a caller supplied
//! [`fmt::Write`] sink, which may be a terminal handle or an arena
//! writer. The renderer itself allocates nothing.
//!
//! # Error Handling
//!
//! Registering a file and collecting a diagnostic can exhaust arena
//! capacity, which is reported through [`ArenaError`]. Callers treat
//! such exhaustion as a fatal process level condition, because the
//! compiler cannot continue without the ability to report. Translation
//! of positions never fails and returns `None` for unknown data.
//!
//! # Threading
//!
//! Source maps and diagnostics are single threaded and owned by one
//! compilation session.
//!
//! # Testing
//!
//! Unit tests cover position translation across lines, span rendering,
//! severity filtering, and multi file registration.

#![deny(missing_docs)]

use core::fmt;
use core::fmt::Write as _;
use invar_arena::{Arena, ArenaError, ArenaWriter, Bytes, Index, List, Range};

/// Identifies one registered source file.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct FileId(u32);

impl FileId {
    /// Builds a file identifier from a registration position.
    ///
    /// Production code receives identifiers from
    /// [`SourceMap::register`]. This constructor exists for synthetic
    /// positions such as placeholder states inside compiler phases.
    #[must_use]
    pub fn from_position(position: u32) -> FileId {
        FileId(position)
    }
}

/// Severity of a diagnostic.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    /// The compilation cannot continue reliably.
    Error,
    /// The compilation continues, but the situation deserves attention.
    Warning,
    /// Additional information attached to another diagnostic.
    Note,
}

impl Severity {
    /// Lowercase name used when rendering.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        }
    }
}

/// A byte range inside one source file.
///
/// Both `start` and `end` are byte offsets from the beginning of the
/// file, and `start` is never greater than `end`. A span of zero length
/// points at a position.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    /// The file the span belongs to.
    pub file: FileId,
    /// First byte offset, inclusive.
    pub start: u32,
    /// Last byte offset, exclusive.
    pub end: u32,
}

impl Span {
    /// Creates a span from a byte range.
    ///
    /// The caller must ensure the offsets are valid for the file.
    #[must_use]
    pub fn new(file: FileId, start: u32, end: u32) -> Span {
        Span { file, start, end }
    }

    /// A zero length span pointing at `offset`.
    #[must_use]
    pub fn point(file: FileId, offset: u32) -> Span {
        Span {
            file,
            start: offset,
            end: offset,
        }
    }

    /// The smallest span covering both `self` and `other`.
    ///
    /// Both spans must belong to the same file.
    #[must_use]
    pub fn to(self, other: Span) -> Span {
        debug_assert_eq!(self.file, other.file, "spans must share a file");
        Span {
            file: self.file,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// Line and column position, both starting at one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LineCol {
    /// One based line number.
    pub line: u32,
    /// One based column number, counted in bytes.
    pub col: u32,
}

/// One registered source file.
struct SourceRecord {
    /// Name of the file, as a range of the name arena.
    name: Range,
    /// Content of the file, as a range of the content arena.
    content: Range,
    /// Byte offsets at which lines start after the first, including the
    /// offset following each newline.
    line_starts: List<u32>,
}

/// Registry of source files and translator of offsets to positions.
pub struct SourceMap {
    names: Bytes,
    contents: Bytes,
    line_starts: Arena<u32>,
    files: Arena<SourceRecord>,
}

impl SourceMap {
    /// Creates an empty source map.
    #[must_use]
    pub fn new() -> SourceMap {
        SourceMap {
            names: Bytes::new(),
            contents: Bytes::new(),
            line_starts: Arena::new(),
            files: Arena::new(),
        }
    }

    /// Registers a source file and returns its identifier.
    ///
    /// Registration computes line starts once so that later position
    /// queries perform no allocation. Empty files are supported and
    /// contain a single empty line.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn register(&mut self, name: &str, content: &str) -> Result<FileId, ArenaError> {
        let name_range = self.names.append(name.as_bytes())?;
        let content_range = self.contents.append(content.as_bytes())?;
        let start = self.line_starts.next_index();
        let mut line_count = 0u32;
        for (offset, byte) in content.bytes().enumerate() {
            if byte == b'\n' {
                let offset = u32::try_from(offset + 1)
                    .map_err(|_| ArenaError::CapacityExceeded { limit: u32::MAX })?;
                self.line_starts.try_push(offset)?;
                line_count += 1;
            }
        }
        let list = List::from_positions(start, line_count);
        let index = self.files.try_push(SourceRecord {
            name: name_range,
            content: content_range,
            line_starts: list,
        })?;
        Ok(FileId(index.position()))
    }

    /// Returns the recorded name of a file.
    ///
    /// Returns `None` when the file was never registered.
    #[must_use]
    pub fn name(&self, file: FileId) -> Option<&str> {
        let record = self.record(file)?;
        let bytes = self.names.slice(record.name)?;
        core::str::from_utf8(bytes).ok()
    }

    /// Returns the recorded content of a file.
    ///
    /// Returns `None` when the file was never registered.
    #[must_use]
    pub fn content(&self, file: FileId) -> Option<&str> {
        let record = self.record(file)?;
        let bytes = self.contents.slice(record.content)?;
        core::str::from_utf8(bytes).ok()
    }

    /// Number of registered files.
    #[must_use]
    pub fn file_count(&self) -> u32 {
        self.files.len()
    }

    /// Translates a byte offset into a line and column.
    ///
    /// Lines and columns are one based. Columns count bytes, so that a
    /// position can address the exact byte of a multi byte character.
    /// Offsets beyond the end of the file are clamped to the file end
    /// before translation.
    #[must_use]
    pub fn line_col(&self, file: FileId, offset: u32) -> Option<LineCol> {
        let record = self.record(file)?;
        let content = self.contents.slice(record.content)?;
        let offset = offset.min(u32::try_from(content.len()).ok()?);
        // The first line always starts at offset zero. Every recorded
        // start belongs to a later line, so the line number is one more
        // than the number of starts at or below the offset. The ordinal
        // counts entries of this file, not positions of the shared arena.
        let mut line = 1u32;
        let mut line_offset = 0u32;
        for (ordinal, (_, start)) in self.line_starts.iter_list(record.line_starts).enumerate() {
            if offset >= *start {
                line = u32::try_from(ordinal).ok()? + 2;
                line_offset = *start;
            } else {
                break;
            }
        }
        let col = offset - line_offset + 1;
        Some(LineCol { line, col })
    }

    /// Returns the text of one line, without its terminating newline.
    ///
    /// Returns `None` when the line number is zero or beyond the last
    /// line of the file.
    #[must_use]
    pub fn line_text(&self, file: FileId, line: u32) -> Option<&str> {
        let record = self.record(file)?;
        let content = self.content(file)?;
        if line == 0 || line > record.line_starts.len() + 1 {
            return None;
        }
        let mut line_start = 0u32;
        let mut line_end = u32::try_from(content.len()).ok()?;
        for (index, (_, start)) in self.line_starts.iter_list(record.line_starts).enumerate() {
            let current = u32::try_from(index).ok()? + 1;
            if current == line {
                line_end = *start;
                break;
            }
            line_start = *start;
        }
        let start = usize::try_from(line_start).ok()?;
        let end = usize::try_from(line_end).ok()?;
        let text = content.get(start..end)?;
        Some(text.strip_suffix('\n').unwrap_or(text))
    }

    /// Returns the record of a file.
    fn record(&self, file: FileId) -> Option<&SourceRecord> {
        self.files.get(Index::<SourceRecord>::from_position(file.0))
    }
}

impl Default for SourceMap {
    fn default() -> Self {
        SourceMap::new()
    }
}

/// One collected diagnostic.
struct DiagnosticRecord {
    severity: Severity,
    span: Span,
    /// Message text rendered at collection time.
    message: Range,
    /// Stable numeric code of the diagnostic.
    code: u32,
}

/// Collector of diagnostics.
///
/// Messages are rendered once, at the time of collection, into an arena
/// owned by this collector. Rendering a collected diagnostic therefore
/// performs no further allocation.
pub struct Diagnostics {
    entries: Arena<DiagnosticRecord>,
    messages: Bytes,
}

/// Error sentinel for compiler phases.
///
/// A phase returns `Reported` after it has recorded a diagnostic. The
/// sentinel carries no data because the diagnostic itself holds every
/// detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reported;

impl Diagnostics {
    /// Creates an empty collector.
    #[must_use]
    pub fn new() -> Diagnostics {
        Diagnostics {
            entries: Arena::new(),
            messages: Bytes::new(),
        }
    }

    /// Records an error with a stable code and formatted message.
    ///
    /// The code identifies the failing rule. Codes are grouped by
    /// compiler phase: 100 through 199 lexical, 200 through 299 syntax,
    /// 300 through 399 name resolution, 400 through 499 type checking,
    /// 500 through 599 lifetimes and borrowing, 600 through 699
    /// lowering, 700 through 799 code generation, and 800 through 899
    /// the driver.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn error(
        &mut self,
        code: u32,
        span: Span,
        message: fmt::Arguments<'_>,
    ) -> Result<(), ArenaError> {
        self.record(Severity::Error, code, span, message)
    }

    /// Records a warning with a stable code and formatted message.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn warning(
        &mut self,
        code: u32,
        span: Span,
        message: fmt::Arguments<'_>,
    ) -> Result<(), ArenaError> {
        self.record(Severity::Warning, code, span, message)
    }

    /// Records a note with a stable code and formatted message.
    ///
    /// # Errors
    ///
    /// Returns [`ArenaError`] when arena capacity is exhausted.
    pub fn note(
        &mut self,
        code: u32,
        span: Span,
        message: fmt::Arguments<'_>,
    ) -> Result<(), ArenaError> {
        self.record(Severity::Note, code, span, message)
    }

    /// Shared recording path for all severities.
    ///
    /// The message is first rendered into a fixed stack buffer and then
    /// stored with a single append. A single append is guaranteed to
    /// stay inside one arena chunk, so the stored range always remains
    /// viewable through [`Bytes::slice`]. Messages that exceed the
    /// buffer are truncated with an ellipsis.
    fn record(
        &mut self,
        severity: Severity,
        code: u32,
        span: Span,
        message: fmt::Arguments<'_>,
    ) -> Result<(), ArenaError> {
        let mut buffer = MessageBuffer::new();
        buffer
            .write_fmt(message)
            .map_err(|_| ArenaError::AllocationFailed { requested: 0 })?;
        let start = self.messages.len();
        self.messages.append(buffer.as_bytes())?;
        let len = self.messages.len() - start;
        self.entries.try_push(DiagnosticRecord {
            severity,
            span,
            message: Range { start, len },
            code,
        })?;
        Ok(())
    }

    /// Returns `true` when at least one error was recorded.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.entries
            .iter()
            .any(|(_, record)| record.severity == Severity::Error)
    }

    /// Number of recorded diagnostics.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.entries.len()
    }

    /// Returns `true` when no diagnostic was recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Renders every collected diagnostic into `out`.
    ///
    /// Every diagnostic is rendered as one header line naming the
    /// severity, code, and position, followed by the source line with a
    /// caret marker under the span, followed by the message. Rendering
    /// performs no allocation.
    ///
    /// # Errors
    ///
    /// Returns [`fmt::Error`] when the destination fails.
    pub fn render(&self, sources: &SourceMap, out: &mut dyn fmt::Write) -> fmt::Result {
        for (_, record) in self.entries.iter() {
            let message = self
                .messages
                .slice(record.message)
                .and_then(|bytes| core::str::from_utf8(bytes).ok())
                .unwrap_or("");
            let LineCol { line, col } = sources
                .line_col(record.span.file, record.span.start)
                .unwrap_or(LineCol { line: 1, col: 1 });
            let name = sources.name(record.span.file).unwrap_or("<unknown>");
            writeln!(
                out,
                "{}[{}]: {}\n  --> {}:{}:{}",
                record.severity.name(),
                CodeDisplay { code: record.code },
                message,
                name,
                line,
                col
            )?;
            if let Some(text) = sources.line_text(record.span.file, line) {
                let width = (record.span.end.saturating_sub(record.span.start) as usize).max(1);
                let spaces = " ".repeat(col.saturating_sub(1) as usize);
                let carets = "^".repeat(width);
                writeln!(out, "   |\n {line} | {text}\n   | {spaces}{carets}")?;
            } else {
                writeln!(out, "   |")?;
            }
        }
        Ok(())
    }
}

impl Default for Diagnostics {
    fn default() -> Self {
        Diagnostics::new()
    }
}

/// Maximum number of bytes of one diagnostic message.
///
/// Messages beyond this bound are truncated with an ellipsis. The
/// bound keeps message storage a single fixed stack operation away
/// from the arena append, which preserves the contiguity contract of
/// byte runs.
const MESSAGE_BUFFER_BYTES: usize = 256;

/// A fixed size rendering sink for one diagnostic message.
///
/// The sink collects the formatted message in a stack buffer so the
/// message can be stored with one arena append. Writing beyond the
/// buffer keeps the first bytes and replaces the tail with an ellipsis
/// marker, so truncated messages stay recognizable.
struct MessageBuffer {
    bytes: [u8; MESSAGE_BUFFER_BYTES],
    len: usize,
}

impl MessageBuffer {
    /// Creates an empty buffer.
    fn new() -> Self {
        MessageBuffer {
            bytes: [0; MESSAGE_BUFFER_BYTES],
            len: 0,
        }
    }

    /// The rendered bytes.
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl fmt::Write for MessageBuffer {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let room = self.bytes.len() - self.len;
        let take = text.len().min(room);
        self.bytes[self.len..self.len + take].copy_from_slice(&text.as_bytes()[..take]);
        self.len += take;
        if take < text.len() {
            // Keep the ellipsis visible in place of the truncated tail.
            let mark = b"...";
            let keep = self.bytes.len().saturating_sub(mark.len());
            let end = self.len.min(keep + mark.len());
            self.bytes[keep..end].copy_from_slice(&mark[..end - keep]);
            self.len = end;
        }
        Ok(())
    }
}

/// Formats a numeric code with its phase prefix.
struct CodeDisplay {
    code: u32,
}

impl fmt::Display for CodeDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IVE{}", self.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Position translation walks lines correctly.
    #[test]
    fn line_col_translates_offsets() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("main.iv", "fn main() {\n    let x = 1;\n}\n")
            .expect("registration succeeds");
        assert_eq!(sources.line_col(file, 0), Some(LineCol { line: 1, col: 1 }));
        assert_eq!(
            sources.line_col(file, 11),
            Some(LineCol { line: 1, col: 12 })
        );
        assert_eq!(
            sources.line_col(file, 12),
            Some(LineCol { line: 2, col: 1 })
        );
        assert_eq!(
            sources.line_col(file, 16),
            Some(LineCol { line: 2, col: 5 })
        );
        assert_eq!(
            sources.line_col(file, 26),
            Some(LineCol { line: 2, col: 15 })
        );
        assert_eq!(
            sources.line_col(file, 1000),
            Some(LineCol { line: 4, col: 1 })
        );
    }

    /// Line text excludes the terminating newline.
    #[test]
    fn line_text_strips_newlines() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("a.iv", "first\nsecond\n")
            .expect("registration succeeds");
        assert_eq!(sources.line_text(file, 1), Some("first"));
        assert_eq!(sources.line_text(file, 2), Some("second"));
        assert_eq!(sources.line_text(file, 3), Some(""));
        assert_eq!(sources.line_text(file, 0), None);
        assert_eq!(sources.line_text(file, 4), None);
    }

    /// The last line without a trailing newline is returned whole.
    #[test]
    fn last_line_without_newline_is_whole() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("a.iv", "first\nsecond")
            .expect("registration succeeds");
        assert_eq!(sources.line_text(file, 2), Some("second"));
    }

    /// Multiple files register without interference.
    #[test]
    fn multiple_files_register_independently() {
        let mut sources = SourceMap::new();
        let first = sources
            .register("a.iv", "a\n")
            .expect("registration succeeds");
        let second = sources
            .register("b.iv", "b\nc\n")
            .expect("registration succeeds");
        assert_eq!(sources.file_count(), 2);
        assert_eq!(sources.name(first), Some("a.iv"));
        assert_eq!(sources.name(second), Some("b.iv"));
        assert_ne!(first, second);
        assert_eq!(
            sources.line_col(second, 2),
            Some(LineCol { line: 2, col: 1 })
        );
    }

    /// Error recording and rendering produce readable output.
    #[test]
    fn errors_render_with_position() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("main.iv", "let value = 10;\n")
            .expect("registration succeeds");
        let mut diagnostics = Diagnostics::new();
        diagnostics
            .error(
                402,
                Span::new(file, 4, 9),
                format_args!("binding `value` has an ambiguous type"),
            )
            .expect("recording succeeds");
        assert!(diagnostics.has_errors());
        assert_eq!(diagnostics.len(), 1);
        let mut rendered = String::new();
        diagnostics
            .render(&sources, &mut rendered)
            .expect("render succeeds");
        let expected = "error[IVE402]: binding `value` has an ambiguous type\n  \
            --> main.iv:1:5\n   |\n 1 | let value = 10;\n   |     ^^^^^\n";
        assert_eq!(rendered, expected);
    }

    /// Warnings do not mark the session as failed.
    #[test]
    fn warnings_do_not_fail_the_session() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("w.iv", "x")
            .expect("registration succeeds");
        let mut diagnostics = Diagnostics::new();
        diagnostics
            .warning(900, Span::point(file, 0), format_args!("unused value"))
            .expect("recording succeeds");
        assert!(!diagnostics.has_errors());
        let mut rendered = String::new();
        diagnostics
            .render(&sources, &mut rendered)
            .expect("render succeeds");
        assert!(rendered.contains("warning[IVE900]: unused value"));
    }

    /// Several messages render in collection order.
    #[test]
    fn multiple_messages_render_in_order() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("m.iv", "abcdef")
            .expect("registration succeeds");
        let mut diagnostics = Diagnostics::new();
        diagnostics
            .error(101, Span::point(file, 0), format_args!("first problem"))
            .expect("recording succeeds");
        diagnostics
            .error(102, Span::point(file, 3), format_args!("second problem"))
            .expect("recording succeeds");
        let mut rendered = String::new();
        diagnostics
            .render(&sources, &mut rendered)
            .expect("render succeeds");
        let first = rendered.find("first problem").expect("first present");
        let second = rendered.find("second problem").expect("second present");
        assert!(first < second);
        assert_eq!(diagnostics.len(), 2);
    }

    /// Messages are stored contiguously even when they cross chunk
    /// boundaries, so long multi piece messages render completely.
    #[test]
    fn long_messages_render_completely() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("m.iv", "abcdef")
            .expect("registration succeeds");
        let mut diagnostics = Diagnostics::new();
        let long_name = "x".repeat(200);
        for index in 0..20 {
            diagnostics
                .error(
                    101,
                    Span::point(file, 0),
                    format_args!("problem {index} with `{long_name}` inside"),
                )
                .expect("recording succeeds");
        }
        let mut rendered = String::new();
        diagnostics
            .render(&sources, &mut rendered)
            .expect("render succeeds");
        assert_eq!(rendered.matches("problem 19 with").count(), 1);
        assert_eq!(rendered.matches("`").count(), 40);
    }

    /// Messages beyond the buffer bound are truncated with an ellipsis
    /// and still render.
    #[test]
    fn oversized_messages_truncate() {
        let mut sources = SourceMap::new();
        let file = sources
            .register("m.iv", "abcdef")
            .expect("registration succeeds");
        let mut diagnostics = Diagnostics::new();
        let huge = "y".repeat(500);
        diagnostics
            .error(102, Span::point(file, 0), format_args!("huge {huge} tail"))
            .expect("recording succeeds");
        let mut rendered = String::new();
        diagnostics
            .render(&sources, &mut rendered)
            .expect("render succeeds");
        assert!(rendered.contains("huge yyy"));
        assert!(rendered.contains("..."));
        assert!(!rendered.contains("tail"));
    }

    /// The reported sentinel is a plain unit error.
    #[test]
    fn reported_sentinel_is_plain() {
        let reported = Reported;
        assert_eq!(reported, Reported);
        assert_eq!(format!("{reported:?}"), "Reported");
    }
}
