//! The metadata Korp uses, from the `<header>` of an analysed document. In
//! the analysed JSONL files the header is the `header` of the first line,
//! as XML text:
//!
//! ```not_rust
//! <header>
//!   <title>Sámi statistihkka 2018</title>
//!   <genre code="facta"/>
//!   <author>
//!     <person firstname="Anders" lastname="Sønstebø" sex="m" born="" nationality=""/>
//!   </author>
//!   <translated_from xml:lang="nob"/>
//!   <year>2018</year>
//!   …
//! </header>
//! ```
//!
//! The header is parsed by [`gtcorpusutil::Header`], which follows the DTD
//! of CorpusTools (corpus.dtd). A header that doesn't follow the DTD is an
//! error: the document fails. But the DTD allows the values to be empty
//! (`<title/>`, `firstname=""`, …), and the metadata is maintained by hand
//! in the corpus repos, so an empty value is `None` here. What is empty is
//! reported by [`Header::warnings`], so that it can be fixed in the corpus,
//! but it never stops a document from being converted.

pub use gtcorpusutil::HeaderError;

/// The fields of the header that Korp uses. Empty values are `None`.
#[derive(Debug, Default, PartialEq)]
pub struct Header {
    /// `<title>`
    pub title: Option<String>,
    /// `<genre code="…"/>` (of the first genre)
    pub genre: Option<String>,
    /// Each `<author>`, in order (at least one).
    pub authors: Vec<Author>,
    /// `<year>`
    pub year: Option<String>,
    /// `<translated_from xml:lang="…"/>` (the first): the language the text
    /// was translated from.
    pub translated_from: Option<String>,
}

/// An `<author>`.
#[derive(Debug, PartialEq)]
pub enum Author {
    /// `<author><unknown/></author>`: the author is not known (said so on
    /// purpose, so not a problem).
    Unknown,
    /// `<author><person firstname="…" lastname="…" nationality="…"/></author>`
    Person {
        firstname: Option<String>,
        lastname: Option<String>,
        nationality: Option<String>,
    },
}

/// A problem with the metadata of a document: which field, and what.
#[derive(Debug, PartialEq)]
pub struct Warning {
    pub field: &'static str,
    pub problem: String,
}

impl Header {
    /// Read the fields Korp uses from the header XML. Fails if the header
    /// doesn't follow corpus.dtd.
    pub fn parse(xml: &str) -> Result<Self, HeaderError> {
        let h = gtcorpusutil::Header::parse(xml)?;
        Ok(Header {
            title: non_empty(&h.title),
            genre: h.genres.first().and_then(|g| g.code.as_deref()).and_then(non_empty),
            authors: h.authors.iter().map(author).collect(),
            year: h.year.as_deref().and_then(non_empty),
            translated_from: h
                .translated_from
                .first()
                .and_then(|l| l.lang.as_deref())
                .and_then(non_empty),
        })
    }

    /// The first author's first name, last name and nationality, if there
    /// is a named author.
    pub fn first_author(&self) -> (Option<&str>, Option<&str>, Option<&str>) {
        match self.authors.first() {
            Some(Author::Person {
                firstname,
                lastname,
                nationality,
            }) => (
                firstname.as_deref(),
                lastname.as_deref(),
                nationality.as_deref(),
            ),
            _ => (None, None, None),
        }
    }

    /// What is missing for Korp. `known_genre` says whether the genre code
    /// maps to one of Korp's categories. A missing translated_from is not a
    /// problem (the text is an original), nor is an author who is said to
    /// be unknown.
    pub fn warnings(&self, known_genre: impl Fn(&str) -> bool) -> Vec<Warning> {
        let mut warnings = vec![];
        let mut warn = |field, problem: &str| {
            warnings.push(Warning {
                field,
                problem: problem.to_string(),
            })
        };
        if self.title.is_none() {
            warn("title", "empty");
        }
        match &self.genre {
            None => warn("genre", "no genre code"),
            Some(code) if !known_genre(code) => {
                warn("genre", &format!("unknown genre code '{code}'"))
            }
            Some(_) => {}
        }
        if let Some(Author::Person {
            firstname: None,
            lastname: None,
            ..
        }) = self.authors.first()
        {
            warn("author", "a person without a name");
        }
        if self.year.is_none() {
            warn("year", "missing or empty");
        }
        warnings
    }
}

fn author(author: &gtcorpusutil::header::Author) -> Author {
    match author {
        gtcorpusutil::header::Author::Person(p) => Author::Person {
            firstname: non_empty(&p.firstname),
            lastname: non_empty(&p.lastname),
            nationality: p.nationality.as_deref().and_then(non_empty),
        },
        gtcorpusutil::header::Author::Unknown => Author::Unknown,
    }
}

fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(h: &Header) -> Vec<&'static str> {
        h.warnings(|code| code == "facta").iter().map(|w| w.field).collect()
    }

    const TAIL: &str = r#"<conversion_status type="standard"/><metadata><uncomplete/></metadata>"#;

    #[test]
    fn full_header() {
        let h = Header::parse(&format!(
            r#"<header>
                <title>Sámi statistihkka 2018</title>
                <genre code="facta"/>
                <author><person firstname="Alf" lastname="Nilsen-Børsskog" sex="m" born="" nationality="FI"/></author>
                <translated_from xml:lang="nob"/>
                <year>2018</year>
                <wordcount>803</wordcount>
                {TAIL}
            </header>"#
        ))
        .unwrap();
        assert_eq!(h.title.as_deref(), Some("Sámi statistihkka 2018"));
        assert_eq!(h.genre.as_deref(), Some("facta"));
        assert_eq!(h.first_author(), (Some("Alf"), Some("Nilsen-Børsskog"), Some("FI")));
        assert_eq!(h.translated_from.as_deref(), Some("nob"));
        assert_eq!(h.year.as_deref(), Some("2018"));
        assert!(fields(&h).is_empty());
    }

    #[test]
    fn empty_and_missing_fields() {
        let h = Header::parse(&format!(
            r#"<header>
                <title/>
                <genre code=""/>
                <author><person firstname="" lastname="" born="" nationality=""/></author>
                <translated_from xml:lang=""/>
                {TAIL}
            </header>"#
        ))
        .unwrap();
        assert_eq!(h.title, None);
        assert_eq!(h.genre, None);
        assert_eq!(h.translated_from, None);
        assert_eq!(h.first_author(), (None, None, None));
        assert_eq!(fields(&h), ["title", "genre", "author", "year"]);
    }

    #[test]
    fn unknown_author_is_not_a_problem() {
        let h = Header::parse(&format!(
            r#"<header><title>T</title><genre code="facta"/><author><unknown/></author><year>2000</year>{TAIL}</header>"#
        ))
        .unwrap();
        assert_eq!(h.authors, [Author::Unknown]);
        assert!(fields(&h).is_empty());
    }

    #[test]
    fn unknown_genre() {
        let h = Header::parse(&format!(
            r#"<header><title>T</title><genre code="hist"/><author><unknown/></author><year>1900</year>{TAIL}</header>"#
        ))
        .unwrap();
        let w = h.warnings(|code| code == "facta");
        assert_eq!(w[0].problem, "unknown genre code 'hist'");
        assert_eq!(fields(&h), ["genre"]);
    }

    #[test]
    fn not_following_the_dtd_is_an_error() {
        assert!(Header::parse("<header><title>T</header>").is_err());
        // no <author>
        assert!(Header::parse(&format!(r#"<header><title>T</title><genre code="facta"/>{TAIL}</header>"#)).is_err());
    }
}
