use std::borrow::Cow;

/// A place in the text of one clause.
///
/// The text still has its escapes and escaped line ends, so an offset in it
/// is an offset in the document.
#[derive(Debug, Clone)]
pub(crate) struct Scan<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Scan<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self { text, at: 0 }
    }

    pub(crate) fn at(&self) -> usize {
        self.at
    }

    pub(crate) fn before(&self) -> &'a str {
        &self.text[..self.at]
    }

    pub(crate) fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    pub(crate) fn take(&mut self, expected: char) -> bool {
        let found = self.rest().starts_with(expected);
        if found {
            self.at += expected.len_utf8();
        }
        found
    }

    pub(crate) fn take_word(&mut self, word: &str) -> bool {
        let found = self
            .rest()
            .strip_prefix(word)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', '{', '!']));
        if found {
            self.at += word.len();
        }
        found
    }

    /// Skip spaces, tabs and escaped line ends.
    pub(crate) fn skip_spaces(&mut self) {
        loop {
            let rest = self.rest();
            let skipped = Self::escaped_line_end(rest)
                .unwrap_or_else(|| rest.len() - rest.trim_start_matches([' ', '\t']).len());
            if skipped == 0 {
                return;
            }
            self.at += skipped;
        }
    }

    /// The text up to the first place that is not escaped and where `ends`
    /// holds for the rest, or up to the end.
    pub(crate) fn raw_until(&mut self, ends: impl Fn(&str) -> bool) -> &'a str {
        let rest = self.rest();
        let mut length = 0;
        while let Some(next) = rest[length..].chars().next() {
            let here = &rest[length..];
            if let Some(escape) = Self::escape(here) {
                length += escape;
            } else if ends(here) {
                break;
            } else {
                length += next.len_utf8();
            }
        }
        self.at += length;
        &rest[..length]
    }

    /// Whether only spaces and a comment are left.
    pub(crate) fn at_end(&mut self) -> bool {
        self.skip_spaces();
        self.rest().is_empty() || self.rest().starts_with('!')
    }

    /// The length of the escape that `text` starts with. A backslash that is
    /// the last character of the document escapes nothing.
    fn escape(text: &str) -> Option<usize> {
        if !text.starts_with('\\') {
            return None;
        }
        if let Some(length) = Self::escaped_line_end(text) {
            return Some(length);
        }
        let escaped = text.strip_prefix('\\')?.chars().next()?;
        Some(1 + escaped.len_utf8())
    }

    pub(crate) fn escaped_line_end(text: &str) -> Option<usize> {
        ["\\\r\n", "\\\n", "\\\r", "\\\x0C"]
            .into_iter()
            .find(|escape| text.starts_with(escape))
            .map(str::len)
    }

    /// `raw` without the spaces at its end, unless they are escaped.
    pub(crate) fn trim_end(raw: &str) -> &str {
        let trimmed = raw.trim_end_matches([' ', '\t']);
        let slashes = trimmed.len() - trimmed.trim_end_matches('\\').len();
        let escaped = slashes % 2 == 1 && trimmed.len() < raw.len();
        &raw[..trimmed.len() + usize::from(escaped)]
    }

    /// Resolve the escapes.
    pub(crate) fn unescape(raw: &str) -> Cow<'_, str> {
        if !raw.contains('\\') {
            return Cow::Borrowed(raw);
        }
        let mut text = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(next) = rest.chars().next() {
            let Some(length) = Self::escape(rest) else {
                text.push(next);
                rest = &rest[next.len_utf8()..];
                continue;
            };
            match &rest[1..length] {
                "n" => text.push('\n'),
                "t" => text.push('\t'),
                "W" => text.push(' '),
                "\n" | "\r" | "\r\n" | "\x0C" => {}
                other => text.push_str(other),
            }
            rest = &rest[length..];
        }
        Cow::Owned(text)
    }

    /// Whether a comment has started in this line: an exclamation mark that
    /// is neither escaped nor in quotes.
    pub(crate) fn ends_in_comment(line: &[u8]) -> bool {
        let (mut quoted, mut escaped) = (false, false);
        for &byte in line {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => quoted = !quoted,
                b'!' if !quoted => return true,
                _ => {}
            }
        }
        false
    }
}
