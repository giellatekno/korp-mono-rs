//! Analysed files, `corpus-xxx/analysed/…/x.html.jsonl`.

pub mod header;

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use giellacgparser::jsonl;

pub use header::Header;

/// An analysed document, opened for reading. The metadata is read when it
/// is opened, the sentences are read one at a time from `sentences`.
pub struct AnalysedDocument {
    /// The `xml:lang` of the document.
    pub lang: String,
    pub header: Header,
    pub sentences: jsonl::Reader<BufReader<File>>,
}

impl AnalysedDocument {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let sentences = jsonl::Reader::open(path)?;
        let document = sentences.document();
        // never fails: what is missing is reported by Header::warnings
        let header = Header::parse(&document.header);
        Ok(AnalysedDocument {
            lang: document.lang.clone(),
            header,
            sentences,
        })
    }
}
