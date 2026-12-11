//! Transform the cohorts of a sentence to the string format needed by the
//! korp_mono file. This format contains each word in the sentence on its own
//! line. Additionaly, each line contains tab-separated properties of that
//! word. Such as this:
//!
//! Sääʹmǩiõl    sääʹmǩiõll    N    N.Pl.Nom    1    SUBJ    3
//! da    da    CC    CC    2    CNP    1
//! kulttuur    kulttuur    N    N.Pl.Nom    3    HNOUN    4
//! jeälltummuš    jeälltummuš    N    N.Sg.Nom    4    HNOUN    0

use std::fmt::Write;

use giellacg_models::{Analysis, Cohort, Pos, Tag};
use string_write_with_replacements::{ReplaceWriter, multi::replace_many_into};

use crate::lemma::Lemmatizer;

fn tags_of<'a>(analysis: &'a Analysis<'a>) -> impl Iterator<Item = &'a Tag<'a>> {
    analysis
        .all_tags()
        // don't include the tags that start with an "<",
        // like <mv>, <ehead>, and <aux>, and also all of these
        // from korp_mono.py:
        // <cohort-with-dynamic-compound> <ext> <cs> <hab>
        // <loc> <gen> <ctjHead>
        .filter(|&tag| !tag.is_sem())
        .filter(|&tag| !tag.is_angle_bracketed())
        .filter(|&tag| !tag.is_err_starts_with("Orth"))
}

/// Turn the cohorts of a sentence into a [`String`].
///
/// Each cohort will be turned into one line, with the fields separated by
/// tab. The fields are, in this order:
///
/// word form, lemma, pos, morpho syntactic description, self_id,
/// functional label, parent_id
pub fn process_sentence<'a, I>(cohorts: I, lemmatizer: &mut impl Lemmatizer) -> String
where
    I: IntoIterator<Item = &'a Cohort<'a>>,
{
    let mut s = String::with_capacity(32);

    for cohort in cohorts {
        let wf = cohort.word_form;

        // Only the giella-cg text format has "¶" cohorts. The JSONL files
        // have them removed.
        if wf == "¶" {
            continue;
        }

        let mut pos = Pos::Unknown;
        let mut func = String::from("X");
        let mut msd = String::from("___");
        let mut lemma = wf.to_string();
        // TODO what should the LEMMA field be, for a word without analysis?
        // The word form, or some kind of blank value?
        let mut dep = cohort.dep;

        if let Some(reading) = cohort.first_reading_with_analysis() {
            let analysis = reading.analysis.as_ref().expect("has analysis");
            lemma = lemmatizer.lemma(wf, reading);
            if let Some(f) = analysis.func {
                func.clear();
                replace_many_into(&mut func, f, &[(">", "→"), ("<", "←")]);
            }
            dep = dep.or(analysis.deprel);
            // No "/" in the msd (Ex/V, Der/PassL, Cmp/SgNom → Ex_V, …), like
            // clean_msd() in korp_mono.py: korp-backend splits cqp's
            // word/lemma/pos/msd/… output on "/" from the right, so a "/" in
            // any attribute but the word shifts the others into the word
            // ("vuvdojuvvon/vuovdit/V" in the KWIC).
            msd.clear();
            for (i, tag) in tags_of(analysis).enumerate() {
                if i > 0 {
                    msd.push('.');
                }
                write!(ReplaceWriter::new(&mut msd, "/", "_"), "{tag}")
                    .expect("write! to String never errors");
            }
            pos = analysis.pos;
        }

        let (self_id, parent_id) = dep.unwrap_or((0, 0));
        writeln!(
            s,
            "{wf}\t{lemma}\t{pos}\t{msd}\t{self_id}\t{func}\t{parent_id}",
            pos = pos.as_str()
        )
        .expect("can always write to String");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::process_sentence;
    use crate::lemma::NoGeneration;
    use giellacgparser::jsonl::SentenceLine;
    use giellacgparser::parse_sentences;

    /// A processed line.
    #[derive(Debug, PartialEq, Eq)]
    struct Processed<'a> {
        word_form: &'a str,
        lemma: &'a str,
        pos: &'a str,
        msd: &'a str,
        self_id: &'a str,
        func: &'a str,
        parent_id: &'a str,
    }

    /// Split an incoming processed line into the fields.
    fn processed_from_str<'a>(s: &'a str) -> Processed<'a> {
        let mut splits = s.split('\t');
        let processed = Processed {
            word_form: splits.next().unwrap(),
            lemma: splits.next().unwrap(),
            pos: splits.next().unwrap(),
            msd: splits.next().unwrap(),
            self_id: splits.next().unwrap(),
            func: splits.next().unwrap(),
            parent_id: splits.next().unwrap(),
        };
        assert_eq!(splits.next(), None);
        processed
    }

    impl<'a> Processed<'a> {
        /// Check if this processed line, is equal to some other processed line
        fn is_equal_to(&self, other: &str) {
            let actual = processed_from_str(other);
            assert_eq!(self.word_form, actual.word_form);
            assert_eq!(self.lemma, actual.lemma);
            assert_eq!(self.pos, actual.pos);
            assert_eq!(self.msd, actual.msd);
            assert_eq!(self.self_id, actual.self_id);
            assert_eq!(self.func, actual.func);
            assert_eq!(self.parent_id, actual.parent_id);
        }
    }

    fn test_case(input_text: &str, expected: Processed) {
        let (rest, sentences) = match parse_sentences(&input_text) {
            Ok((rest, sentences)) => (rest, sentences),
            Err(e) => {
                // failed to parse input -- this shouldn't happen.
                panic!("{e}")
            }
        };
        assert!(rest.is_empty());
        let first = sentences.sentences.first().expect("There is a sentence.");
        let actual = process_sentence(first.cohorts(), &mut NoGeneration);
        expected.is_equal_to(&actual);
    }

    /// The same as [`test_case`], but with the input as a JSONL sentence.
    fn test_case_json(input_json: &str, expected: Processed) {
        let line: SentenceLine = serde_json::from_str(input_json).expect("valid json");
        let cohorts: Vec<_> = line.cohorts().collect();
        let actual = process_sentence(&cohorts, &mut NoGeneration);
        expected.is_equal_to(&actual);
    }

    #[test]
    fn vurkkodanvásttuid_json() {
        test_case_json(
            r#"{"p":0,"s":[{"w":"vurkkodanvásttuid","ds":22,"dp":19,"rs":[{"l":"vástu","ts":["N","Sem/Dummytag","Pl","Acc","<W:0.0>","<cohort-with-dynamic-compound>","<cohort-with-dynamic-compound>","@-F<OBJ"],"s":{"l":"vurkkodit","ts":["Ex/V","TV","Der/NomAct","N","Cmp/SgNom","Cmp","<W:0.0>"]}}]}]}"#,
            Processed {
                word_form: "vurkkodanvásttuid",
                lemma: "[[[GEN:#vurkkodit+V+TV+Der/NomAct+N+Cmp/SgNom+Cmp#vástu+N+Sg+Nom]]]",
                pos: "N",
                msd: "N.Pl.Acc",
                self_id: "22",
                func: "-F←OBJ",
                parent_id: "19\n",
            },
        );
    }

    #[test]
    fn no_slash_in_msd() {
        // korp-backend splits cqp output on "/": none in the msd (see process_sentence)
        test_case_json(
            r#"{"p":0,"s":[{"w":"vuvdojuvvon","ds":14,"dp":13,"rs":[{"l":"vuovdit","ts":["Ex/V","TV","Der/PassL","V","IV","PrfPrc","<W:0.0>","@FS-IMV"]}]}]}"#,
            Processed {
                word_form: "vuvdojuvvon",
                lemma: "vuovdit",
                pos: "V",
                msd: "Ex_V.TV.Der_PassL.V.IV.PrfPrc",
                self_id: "14",
                func: "FS-IMV",
                parent_id: "13\n",
            },
        );
    }

    #[test]
    fn no_analysis_json() {
        // dependency numbers from the cohort even without an analysis
        test_case_json(
            r#"{"p":0,"s":[{"w":"kristendomme","ds":4,"dp":0,"rs":[{"l":"kristendomme","ts":["?","@X"]}]}]}"#,
            Processed {
                word_form: "kristendomme",
                lemma: "kristendomme",
                pos: "UNKNOWN",
                msd: "___",
                self_id: "4",
                func: "X",
                parent_id: "0\n",
            },
        );
    }

    /// ------------------------
    /// Test casene under her:
    /// ----------------

    #[test]
    fn vurkkodanvásttuid() {
        test_case(
            concat!(
                "\"<vurkkodanvásttuid>\"\n",
                "\t\"vástu\" N Sem/Dummytag Pl Acc <W:0.0> <cohort-with-dynamic-compound> <cohort-with-dynamic-compound> @-F<OBJ #22->19\n",
                "\t\t\"vurkkodit\" Ex/V TV Gram/3syll Der/NomAct N Cmp/SgNom Cmp <W:0.0> #22->19\n"
            ),
            Processed {
                word_form: "vurkkodanvásttuid",
                lemma: "[[[GEN:#vurkkodit+V+TV+Der/NomAct+N+Cmp/SgNom+Cmp#vástu+N+Sg+Nom]]]",
                pos: "N",
                msd: "N.Pl.Acc",
                self_id: "22",
                func: "-F←OBJ",
                parent_id: "19\n",
            },
        );
    }

    #[test]
    fn vuosttassadjásaš() {
        //! line that korp-mono-rs generates:
        //!
        //! vuosttas+A+Ord+Cmp/Attr+Cmp#sadjásaš+N+Nom    vuosttas+A+Ord+Cmp/Attr+Cmp#sadjásaš+N+Nom+?    inf

        test_case(
            concat!(
                "\"<vuosttassadjásaš>\"\n",
                "\t\"sadjásaš\" N Sem/Hum_Pos Sg Nom <W:0.0> @<SUBJ #7->3\n",
                "\t\t\"vuosttas\" A Ord Cmp/Attr Cmp <W:0.0> #7->3\n",
            ),
            Processed {
                word_form: "vuosttassadjásaš",
                lemma: "[[[GEN:#vuosttas+A+Ord+Cmp/Attr+Cmp#sadjásaš+N+Sg+Nom]]]",
                pos: "N",
                msd: "N.Sg.Nom",
                self_id: "7",
                func: "←SUBJ",
                parent_id: "3\n",
            },
        );
    }

    #[test]
    #[allow(non_snake_case)]
    fn Áššefáddán() {
        test_case(
            concat!(
                "\"<Áššefáddán>\"\n",
                "\t\"fáddá\" N Sem/Semcon Ess <W:0.0> <cohort-with-dynamic-compound> <cohort-with-dynamic-compound> @SPRED> #1->4\n",
                "\t\t\"ášši\" N Sem/Semcon Cmp/SgNom Cmp <W:0.0> #1->4\n",
            ),
            Processed {
                word_form: "Áššefáddán",
                lemma: "[[[GEN:#ášši+N+Cmp/SgNom+Cmp#fáddá+N+Sg+Nom]]]",
                pos: "N",
                msd: "N.Ess",
                self_id: "1",
                func: "SPRED→",
                parent_id: "4\n",
            },
        );
    }

    #[test]
    fn várreovddasteaddjin() {
        // várri+N+Cmp/SgNom+Cmp#ovddasteaddji+N+NomAg+Nom
        test_case(
            concat!(
                "\"<várreovddasteaddjin>\"\n",
                "\t\"ovddasteaddji\" N Sem/Hum_Pos NomAg Ess <W:0.0> <cohort-with-dynamic-compound> <cohort-with-dynamic-compound> @<SPRED #18->7\n",
                "\t\t\"várri\" N Sem/Plc-elevate Cmp/SgNom Cmp <W:0.0> #18->7\n",
            ),
            Processed {
                word_form: "várreovddasteaddjin",
                lemma: "[[[GEN:#várri+N+Cmp/SgNom+Cmp#ovddasteaddji+N+NomAg+Sg+Nom]]]",
                pos: "N",
                msd: "N.NomAg.Ess",
                self_id: "18",
                func: "←SPRED",
                parent_id: "7\n",
            },
        );
    }

    /// Denne gir ingen mening
    //#[test]
    //fn vástideaddjelágan() {
    //    test_case(
    //        concat!(
    //            "\"<vástideaddjelágan>\"\n",
    //            "\t\"láhka\" N Sem/Rule Sg Loc South Err/Orth <W:0.0> <cohort-with-dynamic-compound> <cohort-with-dynamic-compound> @<ADVL #10->2\n",
    //            "\t\t\"vástideaddji\" N NomAg Sem/Hum Cmp/SgNom Cmp <W:0.0> #10->2\n",
    //        ),
    //        Processed {
    //            word_form: "vástideaddjelágan",
    //            lemma: "[[[GEN:#vástideaddji+N+NomAg+Cmp/SgNom+Cmp#láhka+N+Sg+Nom]]]",
    //            pos: "N",
    //            msd: "N.Sg.Loc.South",
    //            self_id: "10",
    //            func: "←ADVL",
    //            parent_id: "2\n",
    //        },
    //    );
    //}

    #[test]
    fn vejolašvuoña() {
        test_case(
            concat!(
                "\"<vejolašvuoña>\"\n",
                "\t\"vuokŋa\" N Sem/Body Sg Acc <W:0.0> @-FSUBJ> #8->9\n",
                "\t\t\"veadju\" Ex/N Sem/Prod-cogn Der/lasj A Cmp/Attr Cmp <W:0.0> #8->9\n",
                "\t\"vuokŋa\" N Sem/Body Sg Acc <W:0.0> @-FSUBJ> #8->9\n",
                "\t\t\"vejolaš\" A Sem/Dummytag Cmp/Attr Cmp <W:0.0> #8->9\n",
            ),
            Processed {
                word_form: "vejolašvuoña",
                // analyse av ordform: veadju+N+Der/lasj+A+Cmp/Attr+Cmp#vuokŋa+N+Sg+Acc
                lemma: "[[[GEN:#veadju+N+Der/lasj+A+Cmp/Attr+Cmp#vuokŋa+N+Sg+Nom]]]",
                pos: "N",
                msd: "N.Sg.Acc",
                self_id: "8",
                func: "-FSUBJ→",
                parent_id: "9\n",
            },
        );
    }

    /// ------------
    /// De under her feiler fremdeles:
    /// ------------

    //#[test]
    //fn boazujeahkit() {
    //    // boazu+N+Cmp/SgNom+Cmp#jeahkit+V+TV+Der/NomAg+N+Sg	boazu+N+Cmp/SgNom+Cmp#jeahkit+V+TV+Der/NomAg+N+Sg+?	inf
    //    unimplemented!()
    //}

    #[test]
    fn váldinláhkai() {
        // echo "váldinláhkai" | hfst-lookup -q /usr/share/giella/sme/analyser-gt-desc.hfstol
        // váldit+V+TV+Der/NomAct+N+Cmp/SgNom+Cmp#láhki+N+Sg+Ill+Err/Orth-a-á

        test_case(
            concat!(
                "\"<váldinláhkai>\"\n",
                "\t\"láhki\" N Sem/Dummytag Sg Ill Err/Orth-a-á <W:0.0> <cohort-with-dynamic-compound> <cohort-with-dynamic-compound> @<ADVL #45->43\n",
                "\t\t\"váldit\" Ex/V TV Der/NomAct N Sem/Act Cmp/SgNom Cmp <W:0.0> #45->43\n",
            ),
            Processed {
                word_form: "váldinláhkai",
                lemma: "[[[GEN:#váldit+V+TV+Der/NomAct+N+Cmp/SgNom+Cmp#láhki+N+Sg+Ill]]]",
                pos: "N",
                msd: "N.Ess",
                self_id: "1",
                func: "SPRED→",
                parent_id: "4\n",
            },
        );
    }

    #[test]
    fn áiggiduođaštuvvon() {
        test_case(
            concat!(
                "\"<áiggiduođaštuvvon>\"\n",
                "\t\"duođaštit\" Ex/V Ex/TV Gram/3syll Der/PassL <mv> V IV PrfPrc <W:0.0> @IMV #6->2\n",
                "\t\t\"áigi\" N Sem/Time Cmp/SgGen Err/Orth Cmp <W:0.0> #6->2\n",
            ),
            Processed {
                word_form: "áiggiduođaštuvvon",
                // analyse av ordform: áigi+N+Cmp/SgGen+Err/Orth+Cmp#duođaštit+V+TV+Der/PassL+V+IV+PrfPrc
                // Så her, har fjernet Err/ og Gram/, og forandret PrfPrc til Inf
                // ... men den kan ikke genereres
                // LEMMA HER ER IKKE KORREKT:
                lemma: "[[[GEN:#áigi+N+Cmp/SgGen+Cmp#duođaštit+V+TV+Der/PassL+V+IV+Inf]]]",
                pos: "V",
                msd: "IV.PrfPrc",
                self_id: "6",
                func: "IMV",
                parent_id: "2\n",
            },
        );
    }
}
