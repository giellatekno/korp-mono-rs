//! The input to send to the generator, to get the lemma of a reading with
//! sub-readings (a compound or derivation the analyser put together).
//!
//! Moved here from giellacgparser's `reading_lemma.rs`.
//!
//! For
//!
//! ```not_rust
//! "<vurkkodanvásttuid>"
//!     "vástu" N Sem/Dummytag Pl Acc <W:0.0> @-F<OBJ #22->19
//!         "vurkkodit" Ex/V TV Gram/3syll Der/NomAct N Cmp/SgNom Cmp <W:0.0> #22->19
//! ```
//!
//! it is `vurkkodit+V+TV+Der/NomAct+N+Cmp/SgNom+Cmp#vástu+N+Sg+Nom`: the
//! sub-readings first (innermost first), then the top reading, with its tags
//! turned into those of the base form (`Pl Acc` → `Sg Nom`).

use giellacg_models::{Pos, Reading, Tag};

// TODO:
// A skal være +Sg+Nom (Pl => Sg, og Acc|loc|etc => NOm),
// men også: +Ess => +Sg+Nom
// Num skal være +Sg+Nom

/// The generator input for `reading`, which must have an analysis. The
/// parts are separated by `#`, and there is no leading `#`.
pub fn generation_input(reading: &Reading) -> String {
    // The top reading is the last part of the word, so it goes last.
    let mut parts: Vec<String> = reading
        .chain()
        .skip(1)
        .filter(|r| r.analysis.is_some())
        .map(nominalize_sub)
        .collect();
    parts.reverse();
    parts.push(nominalize_top(reading));
    parts.join("#")
}

/// The original analysis of `reading`, written the same way as
/// [`generation_input`], so that the two can be compared in the log: all the
/// tags of all the parts, as they are, but not the weight, syntactic
/// function or dependency.
pub fn original_msd(reading: &Reading) -> String {
    let mut parts: Vec<String> = reading
        .chain()
        .map(|r| {
            let mut s = String::from(r.lemma);
            match &r.analysis {
                Some(analysis) => {
                    for tag in analysis.all_tags() {
                        s.push('+');
                        s.push_str(&tag.to_string());
                    }
                }
                None => s.push_str("+?"),
            }
            s
        })
        .collect();
    parts.reverse();
    parts.join("#")
}

/// Common tags to always remove from the generation string.
/// Returns `true` if the tag should be kept.
fn tag_common_filter(tag: &Tag) -> bool {
    // e.g. <cohort-with-dynamic-compound>
    // or Sem/Ani, etc
    match tag {
        Tag::Allegro => false,
        Tag::Sem(_) => false,

        // always remove dialectal tags (?)
        Tag::South => false,

        Tag::Err(inner) if inner.starts_with("Orth") => false,
        Tag::Err(inner) if inner.starts_with("Confused") => false,
        Tag::Unknown(inner) if inner.starts_with('<') => false,
        _ => true,
    }
}

fn nominalize_top(reading: &Reading) -> String {
    let Some(analysis) = reading.analysis.as_ref() else {
        return reading.lemma.to_string();
    };
    let pos = analysis.pos;

    // For a derived word, the tags start with the secondary tags.
    let mut tags: Vec<Tag> = if analysis.is_derived() {
        analysis
            .all_tags()
            .copied()
            .filter(tag_common_filter)
            .collect()
    } else {
        analysis
            .tags
            .iter()
            .copied()
            .filter(tag_common_filter)
            .collect()
    };

    insert_sg_between_n_ess(&mut tags);
    insert_sg_between_n_nomag_ess(&mut tags);

    let mut s = String::from(reading.lemma);
    s.push('+');
    let tags: Vec<String> = tags
        .into_iter()
        .filter_map(|tag| nominalize_top_tag(pos, tag))
        .map(|tag| match tag {
            Tag::Ex(ex_pos) => Tag::Pos(ex_pos).to_string(),
            tag => tag.to_string(),
        })
        .collect();
    s.push_str(&tags.join("+"));
    s
}

/// In order to turn +Ess into +Sg+Nom (for both +N and +A), we add
/// an +Sg between the pos and +Ess. A later step transforms +Ess
/// to +Nom
fn insert_sg_between_n_ess(tags: &mut Vec<Tag>) {
    let found_at = tags
        .windows(2)
        .position(|w| matches!(w, [Tag::Pos(Pos::N | Pos::A), Tag::Ess]));
    if let Some(index) = found_at {
        tags.insert(index + 1, Tag::Sg);
    }
}

fn insert_sg_between_n_nomag_ess(tags: &mut Vec<Tag>) {
    let found_at = tags
        .windows(3)
        .position(|w| matches!(w, [Tag::Pos(Pos::N), Tag::NomAg, Tag::Ess]));
    if let Some(index) = found_at {
        tags.insert(index + 2, Tag::Sg);
    }
}

/// What to do with each tag of the top reading: `None` removes it,
/// `Some(tag)` turns it into that tag (it may be the same tag).
fn nominalize_top_tag(pos: Pos, tag: Tag) -> Option<Tag> {
    match pos {
        Pos::N | Pos::A => nominalize_top_noun_or_adjective_tag(tag),
        Pos::V => nominalize_top_verb_tag(tag),
        _ => Some(tag),
    }
}

fn nominalize_top_noun_or_adjective_tag(tag: Tag) -> Option<Tag> {
    use Tag::*;
    match tag {
        Pl => Some(Sg),
        Nom | Com | Gen | Ess | Acc | Ill | Loc | Ela | Ine => Some(Nom),
        // Partitive, adessive, allative, ablative, translative, abessive and
        // instructive: cases of fkv (and other Finnic languages), which
        // giellacg-models has no variants for.
        Unknown("Par" | "Ade" | "All" | "Abl" | "Tra" | "Abe" | "Ins") => Some(Nom),
        PxSg2 | PxSg3 | PxDu1 | PxDu2 | PxDu3 | PxPl1 | PxPl2 | PxPl3 => None,
        other => Some(other),
    }
}

fn nominalize_top_verb_tag(tag: Tag) -> Option<Tag> {
    use Tag::*;
    match tag {
        // PrsPrc  er fjernet
        Inf | PrfPrc | Ger | Actio | Indef | Pot | Cond | Imprt | VGen | VAbess | Sup => Some(Inf),
        Ess | Loc | Com | Prs | Prt | Gen | Nom | Sg1 | Sg2 | Sg3 | Du1 | Du2 | Du3 | Pl1 | Pl2
        | Pl3 | ConNeg | ConNegII | Qst | Foc(_) => None,
        other => Some(other),
    }
}

fn nominalize_sub(reading: &Reading) -> String {
    let anl = reading
        .analysis
        .as_ref()
        .expect("filtered on analysis.is_some()");
    let mut s = String::from(reading.lemma);

    let all: Vec<Tag> = anl.all_tags().copied().collect();
    let tags: &[Tag] = match (anl.is_derived(), anl.pos) {
        // not derived N and V: only the tags from the pos on
        (false, Pos::N | Pos::V) => &anl.tags,
        _ => &all,
    };

    let tags = tags.iter().copied().filter(tag_common_filter);
    let push = |s: &mut String, tag: Tag| {
        s.push('+');
        s.push_str(&tag.to_string());
    };
    match anl.pos {
        Pos::N => tags
            .filter(|tag| !matches!(tag, Tag::Gram(_)))
            .map(ex_to_pos)
            .for_each(|tag| push(&mut s, tag)),
        Pos::V => tags
            .filter(|tag| !matches!(tag, Tag::Gram(_)))
            .for_each(|tag| push(&mut s, tag)),
        Pos::A => tags.map(ex_to_pos).for_each(|tag| push(&mut s, tag)),
        _ => tags.for_each(|tag| push(&mut s, tag)),
    }
    s
}

/// `Ex/V` → `V`
fn ex_to_pos(tag: Tag) -> Tag {
    match tag {
        Tag::Ex(pos) => Tag::Pos(pos),
        tag => tag,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_msd_and_input_line_up() {
        let mut reading = Reading::from_tags(
            "vástu",
            ["N", "Sem/Dummytag", "Pl", "Acc", "<W:0.0>", "@-F<OBJ", "#22->19"],
        );
        reading.sub = Some(Box::new(Reading::from_tags(
            "vurkkodit",
            ["Ex/V", "TV", "Gram/3syll", "Der/NomAct", "N", "Cmp/SgNom", "Cmp", "<W:0.0>"],
        )));
        assert_eq!(
            original_msd(&reading),
            "vurkkodit+Ex/V+TV+Gram/3syll+Der/NomAct+N+Cmp/SgNom+Cmp#vástu+N+Sem/Dummytag+Pl+Acc"
        );
        assert_eq!(
            generation_input(&reading),
            "vurkkodit+V+TV+Der/NomAct+N+Cmp/SgNom+Cmp#vástu+N+Sg+Nom"
        );
    }

    #[test]
    fn finnic_cases_to_nom() {
        for case in ["Par", "Ade", "All", "Abl", "Tra", "Abe", "Ins"] {
            let mut reading = Reading::from_tags("neuvo", ["N", "Pl", "Dial/Por", case]);
            reading.sub = Some(Box::new(Reading::from_tags(
                "hevonen",
                ["N", "Cmp/SgNom", "Cmp"],
            )));
            assert_eq!(
                generation_input(&reading),
                "hevonen+N+Cmp/SgNom+Cmp#neuvo+N+Sg+Dial/Por+Nom"
            );
        }
    }
}
