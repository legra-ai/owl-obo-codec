use std::fmt::Write;

/// An OBO document that every compared reader accepts.
pub struct Corpus {
    text: String,
    /// The generated terms, or none for a document from a file.
    terms: Option<usize>,
}

impl Corpus {
    const DEFAULT_TERMS: usize = 40_000;
    /// The size used when `cargo test --all-targets` runs the benchmark
    /// without `--bench`, as a smoke test.
    const SMOKE_TERMS: usize = 50;
    const RELATIONS: [(&str, &str); 4] = [
        ("part_of", "BFO:0000050"),
        ("has_part", "BFO:0000051"),
        ("regulates", "RO:0002211"),
        ("occurs_in", "BFO:0000066"),
    ];

    pub fn from_env() -> Self {
        if let Some(path) = std::env::var_os("BENCH_FILE") {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            return Self { text, terms: None };
        }
        let terms = std::env::var("BENCH_TERMS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(if std::env::args().any(|arg| arg == "--bench") {
                Self::DEFAULT_TERMS
            } else {
                Self::SMOKE_TERMS
            });
        Self::generate(terms)
    }

    pub fn generate(terms: usize) -> Self {
        let mut text = String::with_capacity(terms * 700);
        text.push_str(
            "format-version: 1.4\n\
             data-version: releases/2026-12-01\n\
             subsetdef: goslim_generic \"Generic slim\"\n\
             synonymtypedef: systematic \"Systematic synonym\" EXACT\n\
             default-namespace: bench\n\
             ontology: bench\n",
        );
        for term in 0..terms {
            Self::term(&mut text, term);
        }
        for (name, id) in Self::RELATIONS {
            write!(
                text,
                "\n[Typedef]\nid: {name}\nname: {name}\nnamespace: external\nxref: {id}\n"
            )
            .unwrap();
        }
        Self {
            text,
            terms: Some(terms),
        }
    }

    /// A term in the style of the Gene Ontology.
    fn term(text: &mut String, term: usize) {
        let parent = term / 2;
        let other = term / 3;
        let (relation, _) = Self::RELATIONS[term % Self::RELATIONS.len()];
        let title = format!("process {term} of the cell");
        write!(
            text,
            "\n[Term]\n\
             id: GO:{term:07}\n\
             name: {title}\n\
             namespace: biological_process\n\
             def: \"The {title}, in which a substance, such as \\\"{term}\\\", is changed.\" \
             [GOC:mah, PMID:{term}]\n\
             comment: Note that this term is generated.\n\
             subset: goslim_generic\n\
             synonym: \"activity {term}\" EXACT []\n\
             synonym: \"systematic {term}\" RELATED systematic [GOC:mah]\n\
             xref: Wikipedia:Process_{term}\n\
             is_a: GO:{parent:07} ! process {parent} of the cell\n"
        )
        .unwrap();
        if term.is_multiple_of(4) {
            write!(
                text,
                "intersection_of: GO:{parent:07} ! process {parent} of the cell\n\
                 intersection_of: {relation} GO:{other:07} ! process {other} of the cell\n"
            )
            .unwrap();
        }
        writeln!(
            text,
            "relationship: {relation} GO:{other:07} ! process {other} of the cell"
        )
        .unwrap();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn terms(&self) -> Option<usize> {
        self.terms
    }
}
