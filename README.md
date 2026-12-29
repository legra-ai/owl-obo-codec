# owl-obo-codec

A streaming reader of [OBO 1.4](https://owlcollab.github.io/oboformat/doc/obo-syntax.html)
documents. It gives the axioms of OWL 2 that a document stands for, one by one,
as the types of `owl-structural-model`. Older documents, which say
`format-version: 1.2`, are read in the same way.

It does no file or network I/O of its own. It holds the header, one clause, the
definition of the current term, the relations, and the names of the properties;
each has a limit that you give, and more is a typed error.

## Two passes

`relationship: part_of X:2` is a class restriction or an annotation, and
`part_of` can stand for `BFO:0000050`. The frame of `part_of` says which, and it
often stands at the end of the document. So a document is read twice:

```rust
use std::num::NonZeroUsize;

use owl_obo_codec::{Limits, OboEvent, OboReader, ReadError};
use tokio::io::AsyncRead;

/// `first` and `second` give the same document.
async fn read<R: AsyncRead + Unpin + Send>(
    first: R,
    second: R,
    limits: Limits,
    held_bytes: NonZeroUsize,
) -> Result<(), ReadError> {
    let relations = OboReader::declared_relations(first, limits, held_bytes).await?;
    let mut reader = OboReader::new(second, limits, relations);
    loop {
        match reader.next_event().await? {
            OboEvent::Axiom(axiom) => println!("{axiom:?}"),
            OboEvent::Untranslated(what) => eprintln!("no axiom for {what:?}"),
            OboEvent::End => return Ok(()),
            _ => {}
        }
    }
}
```

A relation that the document does not declare is an object property. If the
document has imports, one of those can declare it, and only that document says
what the relation is and which IRI its ID stands for. The reader does not guess,
so a clause that needs to know this is the error `ImportedRelation`. There are
three ways out:

- let the reader ask with `OboReader::with_relation_context`. It takes any
  `RelationContext`, such as an ontology pool or a store, waits for its answer,
  and asks for each relation once. `ImportedRelation` says what an answer has to
  hold, and where that stands in an OBO or OWL document;
- add the relations yourself with `Relations::declare`;
- read the imported documents first with `OboReader::declared_relations`, and add
  what they declare.

An ID with a prefix, such as `RO:0002202`, says its IRI itself. It is only asked
for where the reader must also know whether the relation is an annotation
property, or is about the class instead of its members: in a `relationship`, in a
definition, and in a `gci_relation`.

`first` and `second` must give the same document. The second pass cannot see
whether they do. If they differ, a relationship can become an annotation or the
other way round, or a relation can get another IRI; the reader does not fail
because of it. A program that reads a file which others may change can compare
its checksum in both passes.

What a relation is, only its `[Typedef]` or your `Relations` say. A declaration
in `owl-axioms` does not change it, as in ROBOT.

## What a document declares

`OboReader::summary` reads a document once, and tells its name, its version, its
imports, its relations, and every class, property and individual that it
declares. An ontology pool can answer from that without the axioms. It is also a
`RelationContext`, so it can explain the relations to a document that imports
this one. If you go on to read the document itself, give its `relations()` to
`OboReader::new`.

- Some declarations depend on a relation that only an import explains. These are
  not among the entities; `unexplained_relations` names those relations.
- The pass makes no axioms of the frames. It therefore finds fewer errors than a
  full read, and does not tell what OWL 2 has no axiom for.

If you need only the relations, `OboReader::declared_relations` takes less work
and memory.

## As a format for any program

A loader or a validator that takes any `OntologyFormat` of
`owl-structural-model` needs no codec of its own. With the feature `format`,
`OboFormat` is that format for OBO:

```toml
owl-obo-codec = { version = "0.0", features = ["format"] }
```

It gives the header with every import first, and then the annotations and
axioms as a stream with back-pressure. It reads the document twice. An error has
its line. A document that is too large is an error of the kind `Limit`, and a
source that fails one of the kind `Source`.

- What OWL 2 has no axiom for is counted: ask `OntologyFormat::passed_over`
  after the last item.
- A clause that needs a relation which only an imported document declares is an
  error of the kind `Refused` that names the relation. The format has no way yet
  to ask for it, and that also holds for its `summarize`, which reads the axioms.
  Use `OboReader::with_relation_context` for such a document.

## What has no axiom

`OboEvent::Untranslated` tells of everything that was read and has no axiom, and
`OboReader::untranslated_count` counts it. Until the count is zero, the axioms
are not all that the document says. It is one of these:

- a qualifier that has no effect, such as `cardinality` on an `is_a`, or a
  `gci_relation` without a `gci_filler`. The axiom is as without it;
- the description or the qualifiers of one reference in the list of a `def` or
  `synonym`. The reference itself is an annotation;
- an `alt_id` of an object property. The other ID is declared and replaced, but
  no annotation names it as an alternative;
- a header clause that another one overrules, such as a second `ontology`, and
  the description of an `idspace`;
- the name of an ontology in `owl-axioms` that is not the one of the header;
- a header macro, `treat-xrefs-as-...`. The references stay annotations;
- `intersection_of` and `union_of` of a relation, and a `relationship` between
  relations that is no annotation;
- an `is_a` of an annotation property;
- a frame that OBO 1.4 does not have;
- an import that is not an IRI, and a `data-version` where the ontology has no
  name, or an IRI as its name.

Classes that a document only mentions are not declared, because that would take
a list of all terms.

## Compared with ROBOT

Published ontologies are mostly made with ROBOT, which uses the OWL API. Where
that differs from the specification, this reader does what ROBOT does, so that
the same term has the same IRI and annotations in both. Examples are
`AB:foo_bar`, which becomes `AB_#foo_bar`; `created_by`, which is
`oboInOwl:created_by`; and a tag that a frame may have once but has twice, which
gives two annotations. ROBOT has no axiom of its own for a cardinality on a
transitive relation, and neither has this reader: such an axiom is outside OWL 2
DL, and the specification would replace it.

This is different, tested with ROBOT 1.9.11:

| Where | ROBOT | This reader |
| --- | --- | --- |
| `intersection_of` or `union_of` of the same term in two frames | one definition of all operands | an error at the second frame |
| Only one `intersection_of` or `union_of` in a frame | equivalent to that one class | an error |
| `[Instance]` frames | logs an error and leaves out the rest of the document | the assertions of the specification |
| A character outside ASCII in an ID | `?`, encoded as `%3F` | its UTF-8 bytes, encoded |
| A `relationship` in the frame of an annotation property | the name of the relation as a text | the annotation that it is |
| Annotations of a definition, if the header has a `logical-definition-view-relation` | left out | kept |
| An ID without a prefix, in a document without `ontology` | belongs to `obo:TEMP` | an error |
| `idspace` clauses, if the header has some other clauses too | sometimes left out, so `terms:title` becomes `obo:terms_title` | always used |
| A name that is both a qualifier and an undeclared property of `property_value` | the IRI of whichever use ROBOT reads first | the property, everywhere |
| An unknown datatype in a `property_value` | an error | a literal of that datatype |

For 20 published ontologies (GO, HP, MONDO, Uberon, CL and others; 3.6 million
axioms) the axioms and annotations are the same in both, but for the classes
that are only mentioned, and three properties in ZFA where ROBOT leaves out an
`idspace`. In these and ChEBI, 504,000 terms together, no term has two frames,
and no definition has a single operand. Reading ChEBI takes 5 MB of memory.

## Performance

`cargo bench --bench comparison` compares this reader with
[fastobo](https://github.com/fastobo/fastobo) 0.15.5, which reads OBO into
frames, and fastobo-owl 0.3.3, which makes OWL axioms of them. This reader makes
the axioms while it reads.

| Document | Reader | CPU time | Peak heap |
| --- | --- | ---: | ---: |
| GO, 37 MB | this reader, axioms | 0.75 s | 0.5 MiB |
| | fastobo and fastobo-owl, axioms | 6.4 s | 241 MiB |
| | fastobo, frames one at a time, no axioms | 2.96 s | 5.8 MiB |
| | fastobo, whole document in several threads, no axioms | 4.7 s | 101 MiB |
| HP, 11 MB | this reader, axioms | 0.23 s | 0.1 MiB |
| | fastobo and fastobo-owl, axioms | 1.93 s | 64 MiB |
| | fastobo, frames one at a time, no axioms | 0.95 s | 2.3 MiB |

CPU time is that of all threads together, on an Apple Silicon laptop. The peak
heap comes from a counting allocator and does not include the text of the
document, which is in memory for every reader.

By the clock, on a GitHub-hosted `ubuntu-latest` runner with 4 processors and a
generated ontology of 40,000 terms and 21 MB, the median of five runs:

| Reader | Threads | Time |
| --- | ---: | ---: |
| this reader, axioms | 1 | 0.40 s |
| fastobo and fastobo-owl, axioms | 4 | 1.30 s |
| fastobo, frames one at a time, no axioms | 1 | 1.28 s |
| fastobo, whole document, no axioms | 4 | 0.68 s |

The two do not give the same axioms: for GO, this reader gives 608,458 and
fastobo-owl 593,845. This reader gives exactly those that ROBOT 1.9.11 gives.

| Where | The specification | ROBOT and this reader | fastobo-owl |
| --- | --- | --- | --- |
| An `alt_id` | an annotation | also a deprecated class that points to the term | as the specification |
| Annotation properties in use | nothing | their declarations and labels | as the specification |
| `created_by`, `creation_date` | `dc:creator`, `dc:date` | `oboInOwl:created_by`, `oboInOwl:creation_date` | as the specification |
| A relation such as `part_of` with an `xref` to BFO or RO | the IRI of the `xref`, and the name as `oboInOwl:shorthand` | as the specification | an IRI of the ontology, with `EquivalentObjectProperties` to the other |

What only ROBOT and this reader give comes from the OWL API, which ROBOT uses.

The weekly [competitor watch](.github/workflows/competitor-watch.yml) runs the
comparison again and opens an issue when one of them wins.

## Where the grammar and the files in use differ

The specification leaves some things open, and published files use forms that
its grammar does not have. The reader does the following.

| Input | What is read |
| --- | --- |
| A comma in a list of cross-references without a space after it | part of the reference, as in the OWL API |
| A space in a cross-reference | part of the reference |
| A qualifier value without quotes, `{a=b}` | the value `b` |
| Any character after a backslash other than `n`, `t`, `W` and a line end | the character itself |
| A backslash at the end of a line | the clause goes on at the next line |
| A synonym without a scope | a related synonym |
| Two IDs of the same name in frames of different kinds | two entities with one IRI |
| A quoted text without its closing quote | an error |

`ClauseReader` gives the frames and clauses alone, without their meaning.
