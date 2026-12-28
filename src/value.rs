use {
    crate::{
        error::{ReadError, SyntaxError},
        text::Scan,
    },
    rdf_structural_model::DocumentPosition,
    std::borrow::Cow,
};

/// The value of a clause, read part by part from left to right.
///
/// Call the methods that the grammar has for the tag, then
/// [`Self::qualifiers`] and [`Self::end`].
#[derive(Debug, Clone)]
pub struct Value<'a> {
    scan: Scan<'a>,
    /// Where the text of `scan` starts.
    start: DocumentPosition,
}

/// A reference to another source, with an optional description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Xref<'a> {
    /// The reference. It may hold spaces, which the grammar does not allow
    /// but files have.
    pub id: Cow<'a, str>,
    /// The text in quotes after it.
    pub description: Option<Cow<'a, str>>,
    /// The qualifiers of this reference alone.
    pub qualifiers: Vec<Qualifier<'a>>,
}

/// One `name="value"` of a block in braces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qualifier<'a> {
    /// What stands before the `=`.
    pub name: Cow<'a, str>,
    /// The value, without its quotes.
    pub value: Cow<'a, str>,
}

/// A list of references in brackets.
// bounded: parts of one clause, whose bytes are limited.
pub type Xrefs<'a> = Vec<Xref<'a>>;

/// The qualifiers of a clause.
// bounded: parts of one clause, whose bytes are limited.
pub type Qualifiers<'a> = Vec<Qualifier<'a>>;

impl<'a> Value<'a> {
    pub(crate) fn new(scan: Scan<'a>, start: DocumentPosition) -> Self {
        Self { scan, start }
    }

    /// A value whose clause was kept: the text from its first character on.
    pub(crate) fn at(text: &'a str, start: DocumentPosition) -> Self {
        Self::new(Scan::new(text), start)
    }

    /// What is still to be read, as it is written.
    pub(crate) fn remaining(&self) -> &'a str {
        self.scan.rest()
    }

    pub(crate) fn remaining_bytes(&self) -> usize {
        self.remaining().len()
    }

    /// All that is left, without its escapes. No comment ends it.
    pub(crate) fn whole(&self) -> Cow<'a, str> {
        Scan::unescape(self.remaining())
    }

    /// Whether a list of references comes next.
    #[must_use]
    pub fn is_list(&mut self) -> bool {
        self.scan.skip_spaces();
        self.scan.rest().starts_with('[')
    }

    /// Where the next part starts.
    #[must_use]
    pub fn position(&self) -> DocumentPosition {
        self.start.after(self.scan.before().as_bytes())
    }

    /// Whether nothing is left but qualifiers and a comment.
    #[must_use]
    pub fn is_finished(&mut self) -> bool {
        self.scan.at_end() || self.scan.rest().starts_with('{')
    }

    /// An identifier: up to a space, a qualifier or a comment.
    ///
    /// # Errors
    ///
    /// Nothing stands there.
    pub fn identifier(&mut self) -> Result<Cow<'a, str>, ReadError> {
        self.scan.skip_spaces();
        let raw = self
            .scan
            .raw_until(|rest| rest.starts_with([' ', '\t', '!', '{']));
        if raw.is_empty() {
            return Err(self.fail(SyntaxError::Identifier));
        }
        Ok(Scan::unescape(raw))
    }

    /// A text in double quotes.
    ///
    /// # Errors
    ///
    /// There is no quote, or no second one.
    pub fn quoted(&mut self) -> Result<Cow<'a, str>, ReadError> {
        self.scan.skip_spaces();
        self.optional_quoted()?
            .ok_or_else(|| self.fail(SyntaxError::Quoted))
    }

    /// Whether a text in double quotes comes next.
    #[must_use]
    pub fn is_quoted(&mut self) -> bool {
        self.scan.skip_spaces();
        self.scan.rest().starts_with('"')
    }

    /// The text up to a qualifier, a comment or the end, without the spaces
    /// around it. It can be empty.
    #[must_use]
    pub fn unquoted(&mut self) -> Cow<'a, str> {
        self.scan.skip_spaces();
        let raw = self.scan.raw_until(|rest| rest.starts_with(['!', '{']));
        Scan::unescape(Scan::trim_end(raw))
    }

    /// `true` or `false`.
    ///
    /// # Errors
    ///
    /// Anything else.
    pub fn boolean(&mut self) -> Result<bool, ReadError> {
        self.scan.skip_spaces();
        if self.scan.take_word("true") {
            Ok(true)
        } else if self.scan.take_word("false") {
            Ok(false)
        } else {
            Err(self.fail(SyntaxError::Boolean))
        }
    }

    /// One reference that is not in a list.
    ///
    /// The qualifiers after it belong to the clause.
    ///
    /// # Errors
    ///
    /// Nothing stands there, or the description has no closing quote.
    pub fn xref(&mut self) -> Result<Xref<'a>, ReadError> {
        self.scan.skip_spaces();
        let raw = self
            .scan
            .raw_until(|rest| rest.starts_with(['"', '!', '{']));
        self.described(raw)
    }

    /// A list of references in brackets, which can be empty.
    ///
    /// # Errors
    ///
    /// There is no list, or it does not end.
    pub fn xrefs(&mut self) -> Result<Xrefs<'a>, ReadError> {
        self.scan.skip_spaces();
        if !self.scan.take('[') {
            return Err(self.fail(SyntaxError::XrefList));
        }
        let mut xrefs = Xrefs::new();
        loop {
            self.scan.skip_spaces();
            if self.scan.take(']') {
                return Ok(xrefs);
            }
            let raw = self
                .scan
                .raw_until(|rest| rest.starts_with(['"', ']', '!', '{']) || Self::separates(rest));
            let mut xref = self.described(raw)?;
            xref.qualifiers = self.qualifiers()?;
            xrefs.push(xref);
            self.scan.skip_spaces();
            if !self.scan.take(',') && !self.scan.rest().starts_with(']') {
                return Err(self.fail(SyntaxError::UnclosedXrefList));
            }
        }
    }

    /// The qualifiers in braces, if there are any.
    ///
    /// # Errors
    ///
    /// The block does not end, or a qualifier has no value.
    pub fn qualifiers(&mut self) -> Result<Qualifiers<'a>, ReadError> {
        self.scan.skip_spaces();
        let mut qualifiers = Qualifiers::new();
        if !self.scan.take('{') {
            return Ok(qualifiers);
        }
        loop {
            self.scan.skip_spaces();
            if self.scan.take('}') {
                return Ok(qualifiers);
            }
            qualifiers.push(self.qualifier()?);
            self.scan.skip_spaces();
            if !self.scan.take(',') && !self.scan.rest().starts_with('}') {
                return Err(self.fail(SyntaxError::UnclosedQualifiers));
            }
        }
    }

    /// Check that only a comment is left.
    ///
    /// # Errors
    ///
    /// The clause goes on.
    pub fn end(mut self) -> Result<(), ReadError> {
        if self.scan.at_end() {
            Ok(())
        } else {
            Err(self.fail(SyntaxError::EndOfLine))
        }
    }

    fn qualifier(&mut self) -> Result<Qualifier<'a>, ReadError> {
        let start = self.scan.clone();
        let name = self
            .scan
            .raw_until(|rest| rest.starts_with(['=', ',', '}']));
        let name = Scan::trim_end(name);
        if name.is_empty() || !self.scan.take('=') {
            self.scan = start;
            return Err(self.fail(SyntaxError::Qualifier));
        }
        self.scan.skip_spaces();
        let value = match self.optional_quoted()? {
            Some(value) => value,
            None => {
                let raw = self
                    .scan
                    .raw_until(|rest| rest.starts_with([' ', '\t', ',', '}']));
                Scan::unescape(raw)
            }
        };
        Ok(Qualifier {
            name: Scan::unescape(name),
            value,
        })
    }

    /// A reference whose text is `raw`, with the description after it.
    fn described(&mut self, raw: &'a str) -> Result<Xref<'a>, ReadError> {
        let id = Scan::trim_end(raw);
        if id.is_empty() {
            return Err(self.fail(SyntaxError::Identifier));
        }
        Ok(Xref {
            id: Scan::unescape(id),
            description: self.optional_quoted()?,
            qualifiers: Qualifiers::new(),
        })
    }

    /// A comma separates references only before a space or the end of the
    /// list: references have commas themselves.
    fn separates(rest: &str) -> bool {
        rest.strip_prefix(',').is_some_and(|after| {
            after.is_empty()
                || after.starts_with([' ', '\t', ']'])
                || Scan::escaped_line_end(after).is_some()
        })
    }

    fn optional_quoted(&mut self) -> Result<Option<Cow<'a, str>>, ReadError> {
        let start = self.scan.clone();
        if !self.scan.take('"') {
            return Ok(None);
        }
        let raw = self.scan.raw_until(|rest| rest.starts_with('"'));
        if !self.scan.take('"') {
            self.scan = start;
            return Err(self.fail(SyntaxError::UnclosedQuote));
        }
        Ok(Some(Scan::unescape(raw)))
    }

    fn fail(&self, error: SyntaxError) -> ReadError {
        ReadError::Syntax {
            position: self.position(),
            error,
        }
    }
}
