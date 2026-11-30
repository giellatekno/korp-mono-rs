//! Korp mono XML file.
//!
//! Represents the final output of a single file. It's an XML file
//! containing the root element `<text>`, with attributes of the text.
//! Inside it contais `<sentence id="N">`, which contains the transformed
//! sentence to the cwb format.
//!
//! Example:
//!
//! ```not_rust
//! <text title="Sääʹmǩiõll da kulttuur jeälltummuš Sääʹm mošttbaŋkk -haʹŋǩǩõõzzâst" lang="sms" orig_lang="" first_name="Marko" last_name="Jouste" nationality="FI" gt_domain="science" date="2018-01-01" datefrom="20180101" dateto="20180101" timefrom="000000" timeto="235959">
//! <sentence id="1">
//! 24    24    Num    Num.Arab.Sg.Acc    1    HNOUN    0
//! </sentence>
//! <sentence id="2">
//! Sääʹmǩiõl    sääʹmǩiõll    N    N.Pl.Nom    1    SUBJ    3
//! da    da    CC    CC    2    CNP    1
//! kulttuur    kulttuur    N    N.Pl.Nom    3    HNOUN    4
//! jeälltummuš    jeälltummuš    N    N.Sg.Nom    4    HNOUN    0
//! ```

use serde::Serialize;

use crate::analysed::AnalysedDocument;
use crate::lemma::Lemmatizer;
use crate::parse_year::parse_year;
use crate::process_sentence;

/// The root element of the korp mono xml file. Deliberately using lower case
/// "t" in "text", so that the element in the final file will be "<text>", and
/// not "<Text>". Don't know if it matters, but you know.
#[allow(non_camel_case_types)]
#[derive(Serialize, Default)]
pub struct text {
    #[serde(rename = "@title")]
    pub title: Option<String>,
    #[serde(rename = "@lang")]
    pub lang: Option<String>,
    #[serde(rename = "@orig_lang")]
    pub orig_lang: Option<String>,
    #[serde(rename = "@first_name")]
    pub first_name: Option<String>,
    #[serde(rename = "@last_name")]
    pub last_name: Option<String>,
    #[serde(rename = "@nationality")]
    pub nationality: Option<String>,
    #[serde(rename = "@gt_domain")]
    pub gt_domain: Option<String>,
    #[serde(rename = "@date")]
    pub date: Option<String>,
    #[serde(rename = "@datefrom")]
    pub datefrom: Option<String>,
    #[serde(rename = "@dateto")]
    pub dateto: Option<String>,
    #[serde(rename = "@timefrom")]
    pub timefrom: Option<String>,
    #[serde(rename = "@timeto")]
    pub timeto: Option<String>,

    //#[serde(flatten)]
    pub sentence: Vec<Sentence>,
}

#[derive(Serialize)]
pub struct Sentence {
    #[serde(rename = "@id")]
    pub id: String,
    #[serde(rename = "$text")]
    pub text: String,
}

impl Sentence {
    fn new(id: String, text: String) -> Self {
        Self { id, text }
    }
}

/// In the <header><genre> of a corpus document, there are many strings that
/// we must consolidate to our categories.
fn genre_map(s: &str) -> &str {
    match s {
        "admin" | "administration" => "administration",
        "bible" => "bible",
        "facta" => "facts",
        "ficti" => "fiction",
        "literature" => "fiction",
        "law" => "law",
        "laws" => "law",
        "news" => "news",
        "science" => "science",
        "blogs" => "blog",
        "wikipedia" => "wikipedia",
        _ => "",
    }
}

impl text {
    /// Turn an analysed document into a korp_mono file. The sentences are
    /// read from the document one at a time, and the lemmas of compounds
    /// and derivations found by `lemmatizer`.
    pub fn from_analysed(
        doc: AnalysedDocument,
        lemmatizer: &mut impl Lemmatizer,
    ) -> anyhow::Result<Self> {
        let AnalysedDocument {
            lang,
            header,
            sentences: mut reader,
        } = doc;

        let gt_domain = match header.genre {
            Some(genre) => Some(genre_map(genre.code.as_str()).to_string()),
            None => Some("".to_string()),
        };

        let (date, datefrom, dateto) = parse_year(header.year.as_deref());

        let (first_name, last_name, nationality) = match header.authors {
            None => (
                Some("".to_string()),
                Some("".to_string()),
                Some("".to_string()),
            ),
            Some(authors) => {
                // anders: for now, we just take the first?
                // what should we do here? there's only one "field"
                // in the outgoing xml structure...
                let person = authors.first().expect("if no authors in original file, would have serialized to None instead of Some(vec), but we have a vec, so it should not be empty.");
                (
                    Some(person.firstname.clone().unwrap_or_default()),
                    Some(person.lastname.clone().unwrap_or_default()),
                    Some(person.nationality.clone().unwrap_or_default()),
                )
            }
        };

        let mut sentence = vec![];
        while let Some(line) = reader.next_sentence() {
            let line = line?;
            let cohorts: Vec<_> = line.cohorts().collect();
            let processed = process_sentence(&cohorts, lemmatizer);
            let id = sentence.len() + 1;
            sentence.push(Sentence::new(id.to_string(), processed));
        }

        Ok(Self {
            title: header.title,
            lang: Some(lang),
            orig_lang: header.translated_from,
            first_name,
            last_name,
            nationality,
            gt_domain,
            date: Some(date),
            datefrom: Some(datefrom),
            dateto: Some(dateto),
            timefrom: Some("000000".to_string()),
            timeto: Some("235959".to_string()),
            sentence,
        })
    }
}
