use std::num::NonZeroUsize;

use fastobo::{
    ast::{EntityFrame, Frame, OboDoc},
    parser::{Parser, SequentialParser, ThreadedParser},
};
use fastobo_owl::IntoOwl;
use horned_owl::{
    model::{HigherKinded, RcAnnotatedComponent, RcStr},
    ontology::component_mapped::ComponentMappedOntology,
};
use owl_obo_codec::{Limits, OboEvent, OboReader};
use tokio::runtime::Runtime;

use crate::corpus::Corpus;

/// One measured reader.
#[derive(Clone, Copy)]
pub enum Subject {
    OwlOboCodec,
    OwlOboCodecCollect,
    FastoboOwl,
    FastoboFrames,
    FastoboThreads,
    FastoboDocument,
}

impl Subject {
    pub const ALL: [Self; 6] = [
        Self::OwlOboCodec,
        Self::OwlOboCodecCollect,
        Self::FastoboOwl,
        Self::FastoboFrames,
        Self::FastoboThreads,
        Self::FastoboDocument,
    ];

    /// The subject chosen by its index in `ALL` through `BENCH_SUBJECT`.
    pub fn from_env() -> Option<Self> {
        let index: usize = std::env::var("BENCH_SUBJECT").ok()?.parse().ok()?;
        Self::ALL.get(index).copied()
    }

    /// The group of comparable subjects. Those that make no axioms are in it
    /// too: we make axioms in less time than they need for the frames alone.
    pub fn operation(self) -> &'static str {
        "read"
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OwlOboCodec => "owl-obo-codec",
            Self::OwlOboCodecCollect => "owl-obo-codec+Vec",
            Self::FastoboOwl => "fastobo+fastobo-owl",
            Self::FastoboFrames => "fastobo-frames",
            Self::FastoboThreads => "fastobo-frames-threads",
            Self::FastoboDocument => "fastobo-document",
        }
    }

    pub fn side(self) -> &'static str {
        match self {
            Self::OwlOboCodec | Self::OwlOboCodecCollect => "ours",
            _ => "competitor",
        }
    }

    /// What [`Self::execute`] counts.
    pub fn counted(self) -> &'static str {
        match self {
            Self::OwlOboCodec | Self::OwlOboCodecCollect | Self::FastoboOwl => "axioms",
            _ => "terms",
        }
    }

    /// Read the corpus once, and return how much was read.
    pub fn execute(self, corpus: &Corpus) -> usize {
        let text = corpus.text();
        let result = match self {
            Self::OwlOboCodec => Codec::new().count(text),
            Self::OwlOboCodecCollect => Codec::new().collect(text),
            Self::FastoboOwl => Fastobo::axioms(text),
            Self::FastoboFrames => Fastobo::frames(SequentialParser::new(text.as_bytes())),
            Self::FastoboThreads => Fastobo::frames(ThreadedParser::new(text.as_bytes())),
            Self::FastoboDocument => Fastobo::terms(&Fastobo::document(text)),
        };
        if let (Some(terms), "terms") = (corpus.terms(), self.counted()) {
            assert_eq!(result, terms, "{} read every term", self.name());
        }
        result
    }
}

/// owl-obo-codec, driven through its async API on a current-thread runtime.
/// Both passes are measured.
struct Codec {
    runtime: Runtime,
}

impl Codec {
    const LIMIT: NonZeroUsize = NonZeroUsize::new(64 << 20).unwrap();

    fn new() -> Self {
        Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("current-thread runtime"),
        }
    }

    async fn reader(text: &str) -> OboReader<&[u8]> {
        let limits = Limits::uniform(Self::LIMIT);
        let relations = OboReader::declared_relations(text.as_bytes(), limits, Self::LIMIT)
            .await
            .expect("the first pass reads the corpus");
        OboReader::new(text.as_bytes(), limits, relations)
    }

    async fn next(reader: &mut OboReader<&[u8]>) -> Option<OboEvent> {
        match reader.next_event().await.expect("the corpus reads") {
            OboEvent::End => None,
            event => Some(event),
        }
    }

    fn count(&self, text: &str) -> usize {
        self.runtime.block_on(async {
            let mut reader = Self::reader(text).await;
            let mut axioms = 0;
            while let Some(event) = Self::next(&mut reader).await {
                axioms += usize::from(matches!(event, OboEvent::Axiom(_)));
            }
            axioms
        })
    }

    fn collect(&self, text: &str) -> usize {
        self.runtime.block_on(async {
            let mut reader = Self::reader(text).await;
            let mut events = Vec::new();
            while let Some(event) = Self::next(&mut reader).await {
                events.push(event);
            }
            let is_axiom = |event: &&OboEvent| matches!(event, OboEvent::Axiom(_));
            events.iter().filter(is_axiom).count()
        })
    }
}

/// fastobo, and fastobo-owl for the axioms.
struct Fastobo;

impl Fastobo {
    fn document(text: &str) -> OboDoc {
        fastobo::from_reader(text.as_bytes()).expect("fastobo reads the corpus")
    }

    fn terms(document: &OboDoc) -> usize {
        let is_term = |frame: &&EntityFrame| matches!(frame, EntityFrame::Term(_));
        document.entities().iter().filter(is_term).count()
    }

    fn frames<'a>(parser: impl Parser<&'a [u8]>) -> usize {
        parser
            .map(|frame| frame.expect("fastobo reads the corpus"))
            .filter(|frame| matches!(frame, Frame::Term(_)))
            .count()
    }

    fn axioms(text: &str) -> usize {
        let ontology: ComponentMappedOntology<RcStr, RcAnnotatedComponent> = Self::document(text)
            .into_owl()
            .expect("fastobo-owl gives the axioms");
        ontology
            .i()
            .into_iter()
            .filter(|component| component.component.is_axiom())
            .count()
    }
}
