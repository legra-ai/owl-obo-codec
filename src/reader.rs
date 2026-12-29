use {
    crate::{
        error::{ReadError, SyntaxError},
        item::{Clause, FrameKind, FrameStart, Item, Tag},
        text::Scan,
        value::Value,
    },
    rdf_structural_model::DocumentPosition,
    std::num::NonZeroUsize,
    tokio::io::{AsyncBufReadExt, AsyncRead, BufReader},
};

const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";

/// Reads the frames and clauses of a document one by one.
///
/// Dropping the future of [`Self::next`] loses nothing: the next call goes on
/// where it stopped.
#[derive(Debug)]
pub struct ClauseReader<R> {
    source: BufReader<R>,
    limit: NonZeroUsize,
    /// The current clause, with its line end.
    // bounded: `limit` bytes.
    line: Vec<u8>,
    /// Where `line` starts.
    start: DocumentPosition,
    /// `line` was handed out, or is not worth it.
    done: bool,
    /// The last byte was a carriage return, so a line feed belongs to it.
    after_return: bool,
    stopped: bool,
}

impl<R: AsyncRead + Unpin + Send> ClauseReader<R> {
    /// Read `source`, whose clauses take at most `clause_bytes` each.
    pub fn new(source: R, clause_bytes: NonZeroUsize) -> Self {
        Self {
            source: BufReader::with_capacity(64 * 1024, source),
            limit: clause_bytes,
            line: Vec::new(),
            start: DocumentPosition::START,
            done: false,
            after_return: false,
            stopped: false,
        }
    }

    /// The next frame or clause. Empty lines and comments are skipped.
    ///
    /// # Errors
    ///
    /// The source fails, a clause is too long, or a line is not OBO. Every
    /// later call then fails too. An error in a *value* is given by the
    /// methods of [`Value`], and the reader goes on.
    pub async fn next(&mut self) -> Result<Option<Item<'_>>, ReadError> {
        if !self.advance().await? {
            return Ok(None);
        }
        let item = Self::item(&self.line, self.start);
        self.stopped = item.is_err();
        item.map(Some)
    }

    /// Go to the next line that is not empty or only a comment, for
    /// [`Self::current`]. `false` at the end of the document.
    pub(crate) async fn advance(&mut self) -> Result<bool, ReadError> {
        if self.stopped {
            return Err(ReadError::Stopped);
        }
        loop {
            match self.read_line().await {
                Ok(true) => {}
                Ok(false) => return Ok(false),
                Err(error) => {
                    self.stopped = true;
                    return Err(error);
                }
            }
            self.done = true;
            if !Self::is_silent(&self.line) {
                return Ok(true);
            }
        }
    }

    /// The item that [`Self::advance`] went to, or `None` at the end of the
    /// document.
    pub(crate) fn current(&self) -> Result<Option<Item<'_>>, ReadError> {
        if self.line.is_empty() {
            return Ok(None);
        }
        Self::item(&self.line, self.start).map(Some)
    }

    /// Read one line, and those that a backslash at its end adds to it.
    async fn read_line(&mut self) -> Result<bool, ReadError> {
        if self.done {
            self.start = self.start.after(&self.line);
            self.line.clear();
            self.done = false;
        }
        loop {
            let read = self.source.fill_buf().await?;
            if read.is_empty() {
                return Ok(!self.line.is_empty());
            }
            let end = memchr::memchr3(b'\n', b'\r', b'\x0C', read);
            // CR LF is one line end, also if a read ends between the two.
            let (piece, ended) = match end {
                _ if self.after_return => (usize::from(read[0] == b'\n'), true),
                Some(at) => (at + 1, read[at] != b'\r'),
                None => (read.len(), false),
            };
            if self.line.len() + piece > self.limit.get() {
                return Err(ReadError::ClauseLimit {
                    position: self.start,
                    limit: self.limit.get(),
                });
            }
            self.line.extend_from_slice(&read[..piece]);
            self.after_return = !ended && end.is_some();
            self.source.consume(piece);
            if ended && !Self::goes_on(&self.line) {
                return Ok(true);
            }
        }
    }

    /// The line without its end.
    fn content(line: &[u8]) -> &[u8] {
        let line = line.strip_suffix(b"\x0C").unwrap_or(line);
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        line.strip_suffix(b"\r").unwrap_or(line)
    }

    /// Whether the line end is escaped. In a comment it cannot be.
    fn goes_on(line: &[u8]) -> bool {
        let content = Self::content(line);
        let slashes = content.iter().rev().take_while(|&&byte| byte == b'\\');
        slashes.count() % 2 == 1 && !Scan::ends_in_comment(content)
    }

    /// Whether the line is empty or only a comment.
    fn is_silent(line: &[u8]) -> bool {
        let line = line.strip_prefix(BYTE_ORDER_MARK).unwrap_or(line);
        line.trim_ascii_start()
            .first()
            .is_none_or(|&byte| byte == b'!')
    }

    fn item(line: &[u8], start: DocumentPosition) -> Result<Item<'_>, ReadError> {
        let content = Self::content(line);
        let mark = if start == DocumentPosition::START && content.starts_with(BYTE_ORDER_MARK) {
            BYTE_ORDER_MARK.len()
        } else {
            0
        };
        let (mark, content) = content.split_at(mark);
        let start = start.after(mark);
        let fail = |at: usize, error| ReadError::Syntax {
            position: start.after(&content[..at]),
            error,
        };
        let text = std::str::from_utf8(content)
            .map_err(|error| fail(error.valid_up_to(), SyntaxError::Utf8))?;
        let mut scan = Scan::new(text);
        scan.skip_spaces();
        let first = scan.at();
        if text[first..].starts_with('\u{FEFF}') {
            return Err(fail(first, SyntaxError::ByteOrderMark));
        }
        if scan.take('[') {
            let name = scan.raw_until(|rest| rest.starts_with(']'));
            if !scan.take(']') {
                return Err(fail(scan.at(), SyntaxError::FrameEnd));
            }
            if !scan.at_end() {
                return Err(fail(scan.at(), SyntaxError::EndOfLine));
            }
            return Ok(Item::Frame(FrameStart {
                kind: FrameKind::of(name.trim()),
                position: start.after(&content[..first]),
            }));
        }
        let tag = scan.raw_until(|rest| rest.starts_with(':')).trim_end();
        if tag.is_empty() || !scan.take(':') {
            return Err(fail(first, SyntaxError::Tag));
        }
        scan.skip_spaces();
        Ok(Item::Clause(Clause {
            tag: Tag::new(tag),
            position: start.after(&content[..first]),
            value: Value::new(scan, start),
        }))
    }
}
