//! Reader throughput and peak heap use against the Rust crates that read OBO:
//! fastobo, and fastobo-owl, which makes OWL axioms of what fastobo read.
//!
//! fastobo-owl gives fewer axioms. We give those that ROBOT gives, with the
//! additions of the OWL API: declarations and labels of annotation properties
//! and a deprecated class for each `alt_id`.
//!
//! Run with `cargo bench --bench comparison`. `BENCH_TERMS` sets the size of
//! the generated ontology; without `--bench`, as under `cargo test`, a small
//! corpus runs as a smoke test. `BENCH_FILE=<path>` reads that document
//! instead. `BENCH_SUBJECT=<index>` runs only that subject repeatedly, for a
//! profiler. `BENCH_RESULTS=<path>` also writes the measurements as TSV for
//! `scripts/competitor_watch.py`.
#![allow(unsafe_code, reason = "the allocator that measures the heap")]

mod corpus;
mod measure;
mod results;
mod subjects;

use measure::{Measurement, PeakAllocator};
use results::ResultsFile;
use subjects::Subject;

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator::new();

fn main() {
    let corpus = corpus::Corpus::from_env();
    // fastobo's threaded parser starts one thread for each.
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    println!(
        "corpus: {} bytes; {processors} processors",
        corpus.text().len()
    );
    if let Some(subject) = Subject::from_env() {
        for _ in 0..10 {
            subject.execute(&corpus);
        }
        return;
    }
    let mut results = ResultsFile::from_env();
    println!("{}", Measurement::HEADER);
    for subject in Subject::ALL {
        let measurement = Measurement::take(&ALLOCATOR, subject, &corpus);
        println!("{measurement}");
        results.record(&measurement);
    }
    results.finish();
}
