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
//!   <translated_from xml:lang="nob"/>
//!   <year>2018</year>
//!   …
//! </header>
//! ```
//!
//! The metadata is maintained by hand in the corpus repos, so nothing in it
//! is required: the header is read as plain XML, and each field Korp uses is
//! looked up on its own. A field that is missing or empty is `None`. What is
//! missing is reported by [`Header::warnings`], so that it can be fixed in
//! the corpus, but it never stops a document from being converted.

/// The fields of the header that Korp uses. Empty values are `None`.
#[derive(Debug, Default, PartialEq)]
pub struct Header {
    /// `<title>`
    pub title: Option<String>,
    /// `<genre code="…"/>`
    pub genre: Option<String>,
    /// Each `<author>`, in order.
    pub authors: Vec<Author>,
    /// `<year>`
    pub year: Option<String>,
    /// `<translated_from xml:lang="…"/>`: the language the text was
    /// translated from.
    pub translated_from: Option<String>,
    /// Why the header couldn't be read, if it couldn't: then all the
    /// fields are `None`.
    pub error: Option<String>,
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
    /// An `<author>` with neither in it.
    Other,
}

/// A problem with the metadata of a document: which field, and what.
#[derive(Debug, PartialEq)]
pub struct Warning {
    pub field: &'static str,
    pub problem: String,
}

impl Header {
    /// Read the fields Korp uses from the header XML. Never fails: a header
    /// that isn't XML gives an empty `Header` with `error` set.
    pub fn parse(xml: &str) -> Self {
        let doc = match roxmltree::Document::parse(xml) {
            Ok(doc) => doc,
            Err(e) => {
                return Header {
                    error: Some(format!("not valid XML: {e}")),
                    ..Header::default()
                };
            }
        };
        let root = doc.root_element();
        Header {
            title: child(root, "title").and_then(text),
            genre: child(root, "genre").and_then(|n| attr(n, "code")),
            authors: children(root, "author").map(author).collect(),
            year: child(root, "year").and_then(text),
            translated_from: child(root, "translated_from")
                .and_then(|n| attr(n, ("http://www.w3.org/XML/1998/namespace", "lang"))),
            error: None,
        }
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
        if let Some(error) = &self.error {
            warn("header", error);
            return warnings;
        }
        if self.title.is_none() {
            warn("title", "missing or empty");
        }
        match &self.genre {
            None => warn("genre", "missing or empty"),
            Some(code) if !known_genre(code) => warn("genre", &format!("unknown genre code '{code}'")),
            Some(_) => {}
        }
        match self.authors.first() {
            None => warn("author", "missing"),
            Some(Author::Person {
                firstname: None,
                lastname: None,
                ..
            }) => warn("author", "a person without a name"),
            Some(Author::Other) => warn("author", "neither a person nor unknown"),
            Some(_) => {}
        }
        if self.year.is_none() {
            warn("year", "missing or empty");
        }
        warnings
    }
}

fn author(node: roxmltree::Node) -> Author {
    if let Some(person) = child(node, "person") {
        Author::Person {
            firstname: attr(person, "firstname"),
            lastname: attr(person, "lastname"),
            nationality: attr(person, "nationality"),
        }
    } else if child(node, "unknown").is_some() {
        Author::Unknown
    } else {
        Author::Other
    }
}

fn children<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
    name: &'static str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &'static str) -> Option<roxmltree::Node<'a, 'i>> {
    children(node, name).next()
}

/// The text of `node` (all of it, also inside child elements), trimmed;
/// `None` if empty.
fn text(node: roxmltree::Node) -> Option<String> {
    let s: String = node
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    non_empty(&s)
}

fn attr<'a, 'n: 'a, N>(node: roxmltree::Node, name: N) -> Option<String>
where
    N: Into<roxmltree::ExpandedName<'a, 'n>>,
{
    node.attribute(name).and_then(non_empty)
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

    #[test]
    fn full_header() {
        let h = Header::parse(
            r#"<header>
                <title>Sámi statistihkka 2018</title>
                <genre code="facta"/>
                <author><person firstname="Alf" lastname="Nilsen-Børsskog" sex="m" born="" nationality="FI"/></author>
                <translated_from xml:lang="nob"/>
                <year>2018</year>
                <wordcount>803</wordcount>
            </header>"#,
        );
        assert_eq!(h.title.as_deref(), Some("Sámi statistihkka 2018"));
        assert_eq!(h.genre.as_deref(), Some("facta"));
        assert_eq!(h.first_author(), (Some("Alf"), Some("Nilsen-Børsskog"), Some("FI")));
        assert_eq!(h.translated_from.as_deref(), Some("nob"));
        assert_eq!(h.year.as_deref(), Some("2018"));
        assert!(fields(&h).is_empty());
    }

    #[test]
    fn empty_and_missing_fields() {
        let h = Header::parse(
            r#"<header>
                <title/>
                <genre code=""/>
                <author><person firstname="" lastname="" sex="" born="" nationality=""/></author>
                <translated_from xml:lang=""/>
            </header>"#,
        );
        assert_eq!(h.title, None);
        assert_eq!(h.genre, None);
        assert_eq!(h.translated_from, None);
        assert_eq!(h.first_author(), (None, None, None));
        assert_eq!(fields(&h), ["title", "genre", "author", "year"]);
    }

    #[test]
    fn unknown_author_is_not_a_problem() {
        let h = Header::parse(
            r#"<header><title>T</title><genre code="facta"/><author><unknown/></author><year>2000</year></header>"#,
        );
        assert_eq!(h.authors, [Author::Unknown]);
        assert!(fields(&h).is_empty());
    }

    #[test]
    fn unknown_genre_and_no_author() {
        let h = Header::parse(r#"<header><title>T</title><genre code="hist"/><year>1900</year></header>"#);
        let w = h.warnings(|code| code == "facta");
        assert_eq!(w[0].problem, "unknown genre code 'hist'");
        assert_eq!(fields(&h), ["genre", "author"]);
    }

    #[test]
    fn not_xml() {
        let h = Header::parse("<header><title>T</header>");
        assert!(h.error.is_some());
        assert_eq!(h.title, None);
        assert_eq!(fields(&h), ["header"]);
    }
}
