//! The `<header>` of an analysed document, which has the metadata of the
//! text. In the analysed JSONL files it is the `header` of the first line,
//! as XML text:
//!
//! ```not_rust
//! <header>
//!   <title>Sámi statistihkka 2018</title>
//!   <genre code="facta"/>
//!   <author>
//!     <person firstname="Anders" lastname="Sønstebø" sex="m" born="" nationality=""/>
//!   </author>
//!   <year>2018</year>
//!   <wordcount>803</wordcount>
//!   <conversion_status type="standard"/>
//!   <availability>
//!     <license type="standard"/>
//!   </availability>
//!   <origFileName>https://www.ssb.no/…</origFileName>
//!   <parallel_text xml:lang="nob" location="sami_statistihkka_2018.pdf"/>
//!   …
//! </header>
//! ```

#![allow(dead_code)]

use serde::Deserialize;

#[derive(Deserialize)]
pub struct Header {
    pub title: Option<String>,
    pub genre: Option<Genre>,
    #[serde(rename = "author")]
    pub authors: Option<Vec<Person>>,
    pub year: Option<String>,
    pub conversion_status: ConversationStatus,
    pub availability: Availability,
    #[serde(rename = "origFileName")]
    pub orig_file_name: Option<String>,
    pub translated_from: Option<String>,
    pub parallel_text: Option<Vec<ParallelText>>,
}

/// `<genre code="facta"/>`
#[derive(Deserialize)]
pub struct Genre {
    #[serde(rename = "@code")]
    pub code: String,
}

/// `<author><person ... /></author>`
#[derive(Deserialize)]
pub struct Author {
    pub person: Person,
}

/// `<person>`. Has many optional attributes.
#[derive(Deserialize)]
pub struct Person {
    #[serde(rename = "@firstname")]
    pub firstname: Option<String>,
    #[serde(rename = "@lastname")]
    pub lastname: Option<String>,
    #[serde(rename = "@sex")]
    pub sex: Option<String>,
    #[serde(rename = "@born")]
    pub born: Option<String>,
    #[serde(rename = "@nationality")]
    pub nationality: Option<String>,
}

/// `<conversion_status type="standard"/>`
#[derive(Deserialize)]
pub struct ConversationStatus {
    #[serde(rename = "@type")]
    pub r#type: Option<String>,
}

/// `<availability><license type="standard"/></availability>`
#[derive(Deserialize)]
pub struct Availability {
    pub license: Option<License>,
}

/// `<availability><license type="standard"/></availability>`
#[derive(Deserialize)]
pub struct License {
    #[serde(rename = "@type")]
    r#type: Option<String>,
}

/// <parallel_text xml:lang="nob" location="sami_statistihkka_2018.pdf"/>
#[derive(Deserialize)]
pub struct ParallelText {
    #[serde(rename = "@xml:lang")]
    pub lang: Option<String>,
    #[serde(rename = "@location")]
    pub location: Option<String>,
}
