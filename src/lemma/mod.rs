//! The lemma of a word in the korp_mono file.
//!
//! For most readings, the lemma is just the reading's lemma. But a reading
//! with sub-readings is a compound or derivation that the analyser put
//! together, and its lemma (e.g. `vástu`) is only the lemma of the last
//! part. The lemma of the whole word is found by sending the analysis,
//! turned into that of the base form, to the generator.

mod gen_input;
mod generate;

use giellacg_models::Reading;

pub use gen_input::{generation_input, original_msd};
pub use generate::{Fst, GenStatus, Generator, GeneratorPool};

/// Finds the lemma of a word, from its reading.
pub trait Lemmatizer {
    fn lemma(&mut self, word_form: &str, reading: &Reading) -> String;
}

/// Generate the lemmas of compounds and derivations with a generator, and
/// keep what was done, for the log.
pub struct GeneratingLemmatizer<'g> {
    pub generator: &'g mut Generator,
    pub statuses: Vec<GenStatus>,
}

impl<'g> GeneratingLemmatizer<'g> {
    pub fn new(generator: &'g mut Generator) -> Self {
        Self {
            generator,
            statuses: vec![],
        }
    }
}

impl Lemmatizer for GeneratingLemmatizer<'_> {
    fn lemma(&mut self, word_form: &str, reading: &Reading) -> String {
        if !reading.has_sub() {
            return reading.lemma.to_string();
        }
        let input = generation_input(reading);
        let (lemma, attempts) = self.generator.generate(&input);
        self.statuses.push(GenStatus {
            word_form: word_form.to_string(),
            original_msd: original_msd(reading),
            attempts,
        });
        // When nothing could be generated, use the word form.
        // TODO: or the lemma of the last part?
        lemma.unwrap_or_else(|| word_form.trim().to_string())
    }
}

/// Don't generate anything: the lemma of a compound or derivation is the
/// generator input, as `[[[GEN:#…]]]`, which is what korp-mono-fill-gen
/// used to look for. Used with `--no-fill-gen`, and in tests.
pub struct NoGeneration;

impl Lemmatizer for NoGeneration {
    fn lemma(&mut self, _word_form: &str, reading: &Reading) -> String {
        if reading.has_sub() {
            format!("[[[GEN:#{}]]]", generation_input(reading))
        } else {
            reading.lemma.to_string()
        }
    }
}
