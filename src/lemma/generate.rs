//! Generating lemmas with a generator fst, using the rust port of hfst.
//!
//! This was the korp-mono-fill-gen program, which ran after korp-mono and
//! replaced `[[[GEN:…]]]` placeholders in the korp_mono files. Now the lemma
//! is generated right away, from the reading.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use hfst::hfst_input_stream::HfstInputStream;
use hfst::hfst_transducer::{AnyTransducer, HfstTransducer};
use hfst::transducer::{Transducer, UnweightedTables, WeightedTables};

use crate::logging;

/// An optimized-lookup (`.hfstol`) transducer.
#[derive(Clone)]
pub enum Fst {
    Weighted(HfstTransducer<Transducer<WeightedTables>>),
    Unweighted(HfstTransducer<Transducer<UnweightedTables>>),
}

impl Fst {
    /// Load the first transducer in the `.hfstol` file at `path`.
    pub fn load(path: &Path) -> anyhow::Result<Fst> {
        let filename = path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("fst path is not utf-8: {}", path.display()))?;
        let mut stream = HfstInputStream::new_filename(filename)
            .map_err(|e| anyhow::anyhow!("can't open {}: {e}", path.display()))?;
        let transducer = stream
            .read()
            .map_err(|e| anyhow::anyhow!("can't read a transducer from {}: {e}", path.display()))?;
        match transducer {
            AnyTransducer::OlW(t) => Ok(Fst::Weighted(t)),
            AnyTransducer::OlU(t) => Ok(Fst::Unweighted(t)),
            _ => anyhow::bail!(
                "{} is not an optimized-lookup (.hfstol) transducer",
                path.display()
            ),
        }
    }

    /// Look up `input`, and return the outputs, best first. Flag
    /// diacritics are obeyed.
    pub fn lookup(&mut self, input: &str) -> Vec<String> {
        // no limit on the number of results, and no time cutoff
        let result = match self {
            Fst::Weighted(t) => t.lookup_fd_string(input, -1, 0.0),
            Fst::Unweighted(t) => t.lookup_fd_string(input, -1, 0.0),
        };
        match result {
            Ok(paths) => {
                let mut paths: Vec<_> = paths.into_iter().collect();
                paths.sort_by(|a, b| a.first.total_cmp(&b.first));
                paths
                    .into_iter()
                    .map(|path| without_ats::without_ats(&path.second.concat()))
                    .collect()
            }
            Err(e) => {
                tracing::error!(
                    target: logging::ERROR,
                    "{}",
                    logging::columns([&format!("generator lookup of {input} failed: {e}")])
                );
                vec![]
            }
        }
    }
}

/// One attempt at generating a lemma.
pub struct GenAttempt {
    /// Input sent to the generator.
    pub input: String,
    /// What the generator gave back. The first one is used.
    pub result: Vec<String>,
}

impl GenAttempt {
    pub fn is_success(&self) -> bool {
        !self.result.is_empty()
    }
}

/// Everything that was tried when generating the lemma of one word, for
/// the log.
pub struct GenStatus {
    /// The word form we're generating the lemma for.
    pub word_form: String,
    /// The original analysis, see [`original_msd`](super::original_msd).
    pub original_msd: String,
    /// All the attempts made at generating a lemma, in order. Only the last
    /// one can be a success.
    pub attempts: Vec<GenAttempt>,
}

/// A generator fst, with a cache of the lookups it has done.
#[derive(Clone)]
pub struct Generator {
    fst: Fst,
    cache: HashMap<String, Vec<String>>,
}

impl Generator {
    pub fn new(fst: Fst) -> Self {
        Self {
            fst,
            cache: HashMap::new(),
        }
    }

    fn lookup(&mut self, input: &str) -> Vec<String> {
        if let Some(result) = self.cache.get(input) {
            return result.clone();
        }
        let result = self.fst.lookup(input);
        self.cache.insert(input.to_string(), result.clone());
        result
    }

    /// Generate the lemma from the generation input `gen_input` (see
    /// [`generation_input`](super::generation_input)). The input is cleaned
    /// first, and then each of the [`GENERATION_STRATEGIES`] that apply is
    /// tried, in order, until one gives a result.
    ///
    /// Returns the lemma, if one was found, and what was tried.
    pub fn generate(&mut self, gen_input: &str) -> (Option<String>, Vec<GenAttempt>) {
        let cleaned = clean_gen_input(gen_input);
        let mut attempts = vec![];
        for strategy in GENERATION_STRATEGIES {
            let Some(input) = strategy(&cleaned) else {
                continue;
            };
            let result = self.lookup(&input);
            let lemma = result.first().cloned();
            attempts.push(GenAttempt { input, result });
            if lemma.is_some() {
                return (lemma, attempts);
            }
        }
        (None, attempts)
    }
}

/// A [`Generator`] for each thread that needs one. Lookups in an fst need
/// `&mut`, so the threads can't share one.
pub struct GeneratorPool {
    template: Generator,
    free: Mutex<Vec<Generator>>,
}

impl GeneratorPool {
    pub fn new(fst: Fst) -> Self {
        Self {
            template: Generator::new(fst),
            free: Mutex::new(vec![]),
        }
    }

    /// Run `f` with a generator that no other thread is using.
    pub fn with<R>(&self, f: impl FnOnce(&mut Generator) -> R) -> R {
        let taken = self.free.lock().expect("not poisoned").pop();
        let mut generator = taken.unwrap_or_else(|| self.template.clone());
        let result = f(&mut generator);
        self.free.lock().expect("not poisoned").push(generator);
        result
    }
}

// Remove tags that the generator never accepts. Each compound part
// (separated by '#') is cleaned separately, so that a tag right before
// a '#' isn't glued together with the lemma of the next part.
fn clean_gen_input(s: &str) -> String {
    s.split('#')
        .map(|part| {
            part.split('+')
                .filter(|tag| match tag.as_bytes() {
                    b"Qst" => false,
                    b"Allegro" => false,
                    b"Gram/3syll" => false,
                    [b'S', b'e', b'm', b'/', ..] => false,
                    [b'F', b'o', b'c', b'/', ..] => false,
                    // PxSg1, PxDu2, PxPl3, ...
                    [b'P', b'x', _, _, _] => false,
                    _ => true,
                })
                // Ex/V -> V
                .map(|tag| tag.strip_prefix("Ex/").unwrap_or(tag))
                .collect::<Vec<_>>()
                .join("+")
        })
        .collect::<Vec<_>>()
        .join("#")
}

/// The ways of changing the input to try to get a generation. Each returns
/// `None` if it doesn't apply to the input.
const GENERATION_STRATEGIES: [fn(&str) -> Option<String>; 4] = [
    // The input unaltered. MUST be tried first.
    initial,
    try_replace_n_sg_nom_with_n_pl_nom,
    try_compoundonly_v_inf_to_exv_dera_a_sg_nom,
    try_replace_inf_with_prfprc,
];

// The "initial" (do-nothing) strategy. Doesn't change anything in the input,
// and is always possible to do.
fn initial(s: &str) -> Option<String> {
    Some(s.to_string())
}

/// Some nouns only exist in plural.
fn try_replace_n_sg_nom_with_n_pl_nom(s: &str) -> Option<String> {
    s.contains("N+Sg+Nom")
        .then(|| s.replace("N+Sg+Nom", "N+Pl+Nom"))
}

fn try_replace_inf_with_prfprc(s: &str) -> Option<String> {
    s.contains("+Inf").then(|| s.replace("+Inf", "+PrfPrc"))
}

fn try_compoundonly_v_inf_to_exv_dera_a_sg_nom(s: &str) -> Option<String> {
    if !s.contains("+Cmp") {
        return None;
    }

    if let Some((before, after)) = s.rsplit_once("+V+IV+Inf") {
        Some(format!("{before}+Ex/V+Der/A+A+Sg+Nom{after}"))
    } else if let Some((before, after)) = s.rsplit_once("+V+TV+Inf") {
        Some(format!("{before}+Ex/V+Der/A+A+Sg+Nom{after}"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean() {
        assert_eq!(
            clean_gen_input(
                "vurkkodit+Ex/V+TV+Gram/3syll+Der/NomAct+N+Cmp/SgNom+Cmp#vástu+N+Sem/Dummytag+Sg+Nom"
            ),
            "vurkkodit+V+TV+Der/NomAct+N+Cmp/SgNom+Cmp#vástu+N+Sg+Nom"
        );
        assert_eq!(clean_gen_input("x+N+Sg+Nom+PxSg3+Qst"), "x+N+Sg+Nom");
    }
}
