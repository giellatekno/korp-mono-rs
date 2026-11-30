mod analysed;
mod korp_mono;
mod lemma;
mod parse_year;
mod process_sentence;

use std::collections::HashMap;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use clap::{Parser, ValueEnum};
use gtcorpusutil::{AnalysedFilePath, KorpMonoFilePath, Root};
use indicatif::{ProgressBar, ProgressStyle};
use rayon::prelude::*;

use crate::analysed::AnalysedDocument;
use crate::korp_mono::KorpMonoFile;
use crate::lemma::{Fst, GenStatus, GeneratingLemmatizer, GeneratorPool, NoGeneration};
use crate::process_sentence::process_sentence;

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
enum Section {
    /// This section has nothing extra in the corpus name, i.e. it is just
    /// "corpus-xxx"
    Open,
    /// The closed section, indicated by the corpus name containing "-x-closed"
    Closed,
}

/// Turn analysed jsonl files in the analysed/ directory into vrt xml files
/// in the korp_mono/ directory.
///
/// The lemmas of compounds and derivations that the analyser put together
/// are generated with the generator fst of the language.
///
/// The directory where the corpus directory is stored, is taken to be
/// `{gut_root}/giellalt` if `gut` is installed on the system. Otherwise, it
/// can be specified with the `corpus-root` argument.
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Language you want to process, in 3-letter ISO-639-3 code, e.g. `nob` or `sme`.
    language: String,

    /// Directory where the corpus directories are stored.
    ///
    /// It is customary to keep all `corpus-xxx[...]` directories in a
    /// common directory, and often this directory is named `giellalt` (the
    /// same as the organiztion name is on github).
    #[arg(long)]
    root: Option<PathBuf>,

    /// Which subsection(s) of the corpus to to skip.
    #[arg(long = "skip", long = "skip-section", value_enum)]
    skip_section: Vec<Section>,

    /// Don't generate lemmas. The lemma of a compound or derivation is then
    /// the generator input, as `[[[GEN:#…]]]`.
    #[arg(long)]
    no_fill_gen: bool,

    /// The path to the .hfstol to use for generating lemma forms. If
    /// not given, it defaults to 'generator-gt-norm.hfstol' for the
    /// language, searched in the standard positions.
    #[arg(long)]
    generator_fst: Option<PathBuf>,

    /// Only run for these files.
    files: Option<Vec<PathBuf>>,
}

/// Convert one analysed file, and write the korp_mono file. Returns what
/// was done to generate lemmas.
fn convert_file(
    analysed_file: AnalysedFilePath,
    generators: Option<&GeneratorPool>,
) -> anyhow::Result<Vec<GenStatus>> {
    let doc = AnalysedDocument::open(&analysed_file.to_path_buf())?;
    let (korp_mono_file, statuses) = match generators {
        Some(pool) => pool.with(|generator| {
            let mut lemmatizer = GeneratingLemmatizer::new(generator);
            let file = KorpMonoFile::from_analysed(doc, &mut lemmatizer)?;
            anyhow::Ok((file, lemmatizer.statuses))
        })?,
        None => (KorpMonoFile::from_analysed(doc, &mut NoGeneration)?, vec![]),
    };
    write_korpmono_file(&KorpMonoFilePath::from(analysed_file), &korp_mono_file)?;
    Ok(statuses)
}

fn write_korpmono_file(
    path: &KorpMonoFilePath,
    korp_mono_file: &KorpMonoFile,
) -> anyhow::Result<()> {
    let p = path.to_path_buf();
    let parent = p.parent().expect("path to file has a parent directory");
    std::fs::create_dir_all(parent)
        .with_context(|| format!("can't create directory {}", parent.display()))?;
    let file =
        std::fs::File::create(&p).with_context(|| format!("can't create {}", p.display()))?;
    let mut writer = BufWriter::new(file);
    quick_xml::se::to_utf8_io_writer(&mut writer, korp_mono_file)
        .with_context(|| format!("can't write {}", p.display()))?;
    writer.flush()?;
    Ok(())
}

/// Keeps the generation log (GENERATION_LOG.txt), and counts how it went.
struct GenerationLog {
    log: BufWriter<std::fs::File>,
    occurrences: u64,
    successes: u64,
    not_found: HashMap<String, u64>,
}

impl GenerationLog {
    fn create(path: &str) -> anyhow::Result<Self> {
        let file = std::fs::File::create(path)
            .with_context(|| format!("can't open generation log file ({path}) for writing"))?;
        Ok(Self {
            log: BufWriter::new(file),
            occurrences: 0,
            successes: 0,
            not_found: HashMap::new(),
        })
    }

    fn add(&mut self, statuses: Vec<GenStatus>) -> std::io::Result<()> {
        let log = &mut self.log;
        for status in statuses {
            writeln!(log, "word form: {}\n", status.word_form.trim())?;
            write!(log, "{}", status.reading)?;

            for (i, attempt) in status.attempts.iter().enumerate() {
                writeln!(log, "  - generate attempt #{}:", i + 1)?;
                writeln!(log, "    input: {}", attempt.input)?;

                if attempt.result.is_empty() {
                    writeln!(log, "    output: [no generation hit]")?;
                } else {
                    writeln!(log, "    output:")?;
                    for res in &attempt.result {
                        writeln!(log, "      - {res}")?;
                    }
                }
            }
            writeln!(log)?;

            self.occurrences += 1;
            if status.is_success() {
                self.successes += 1;
            } else {
                *self.not_found.entry(status.word_form).or_insert(0) += 1;
            }
        }
        Ok(())
    }

    /// Flush the log, and write NOT_GENERATED.txt: the word forms that
    /// couldn't be generated, and how many times, most first.
    fn finish(mut self, not_generated_path: &str) -> anyhow::Result<()> {
        self.log.flush()?;

        let mut not_found: Vec<(String, u64)> = self.not_found.into_iter().collect();
        not_found.sort_unstable_by(|(a, n), (b, m)| m.cmp(n).then(a.cmp(b)));
        let mut f = BufWriter::new(std::fs::File::create(not_generated_path)?);
        for (word_form, n) in not_found {
            writeln!(f, "{}\t{n}", word_form.trim())?;
        }
        f.flush()?;

        println!("number of lemmas to generate: {}", self.occurrences);
        println!("number of successfully generated: {}", self.successes);
        println!("Forms that could not be generated written to {not_generated_path}");
        Ok(())
    }
}

fn determine_root_and_files(
    root: Option<PathBuf>,
    files: Option<Vec<PathBuf>>,
    skip_open: bool,
    skip_closed: bool,
    lang: &str,
) -> anyhow::Result<(Root, Vec<AnalysedFilePath>)> {
    // given: root files
    //          -    -     get root from gut config, process all files in lang
    //          x    -     process all files in lang, from the given root
    //          -    x     determine root, make sure all files are in the same root/analysed/ dir,
    //                     then process those files
    //          x    x     make sure all files given are in the root, then process those given files
    let root = match (root, files) {
        (Some(_root), Some(_files)) => unimplemented!(),
        (None, Some(_files)) => unimplemented!(),
        (Some(root), None) => Root::new(root),
        (None, None) => Root::from_gut_config()?,
    };

    let mut files = vec![];
    for corpus in root
        .corpora()
        .filter(|corpus| corpus.corpus_name.lang == lang)
        // the -orig corpora have no analysed/ directory
        .filter(|corpus| !corpus.corpus_name.is_orig)
        .filter(|corpus| !skip_open || !corpus.corpus_name.is_open())
        .filter(|corpus| !skip_closed || !corpus.corpus_name.is_closed())
    {
        for file in corpus.into_analysed().jsonl_files() {
            match file {
                Ok(file) => files.push(file),
                Err(e) => eprintln!("warning: skipping: {e}"),
            }
        }
    }
    Ok((root, files))
}

fn main() -> anyhow::Result<()> {
    let Args {
        language: lang,
        skip_section: skip_sections,
        root,
        no_fill_gen,
        generator_fst,
        files,
    } = Args::parse();

    let skip_open = skip_sections.contains(&Section::Open);
    let skip_closed = skip_sections.contains(&Section::Closed);
    if skip_open && skip_closed {
        anyhow::bail!(
            "both `--skip-section open` and `--skip-section closed` given. nothing to process, aborting"
        );
    }

    let generators = if no_fill_gen {
        None
    } else {
        let path = generator_fst
            .or_else(|| gtcorpusutil::find_lang_resource(&lang, "generator-gt-norm.hfstol"))
            .ok_or_else(|| anyhow::anyhow!("no generator-gt-norm.hfstol found for lang {lang}"))?;
        println!("loading generator {}", path.display());
        Some(GeneratorPool::new(Fst::load(&path)?))
    };

    let (_root, files) = determine_root_and_files(root, files, skip_open, skip_closed, &lang)?;

    let nfiles = files.len();
    print!("korp_mono: {lang} ");
    match (skip_open, skip_closed) {
        (false, false) => print!("(both open and closed)"),
        (false, true) => print!("(only open - closed skipped)"),
        (true, false) => print!("(only closed - open skipped)"),
        (true, true) => unreachable!("should have already bailed above"),
    }
    println!(" {nfiles} files to process...");

    let generation_log = match generators {
        Some(_) => Some(Mutex::new(GenerationLog::create("GENERATION_LOG.txt")?)),
        None => None,
    };

    let pb = ProgressBar::new(nfiles as u64);
    let nerrors = AtomicU64::new(0);
    pb.set_style(ProgressStyle::with_template("{wide_bar} {pos}/{len} {msg}").unwrap());
    pb.set_message("0 errors");

    files.into_par_iter().for_each(|file| {
        let path = file.to_path_buf();
        match convert_file(file, generators.as_ref()) {
            Ok(statuses) => {
                if let Some(log) = &generation_log {
                    let mut log = log.lock().expect("not poisoned");
                    if let Err(e) = log.add(statuses) {
                        pb.println(format!("can't write to generation log: {e}"));
                    }
                }
            }
            Err(e) => {
                let n = nerrors.fetch_add(1, Ordering::Relaxed) + 1;
                pb.set_message(format!("{n} errors"));
                pb.println(format!("{}: {e:#}", path.display()));
            }
        }
        pb.inc(1);
    });
    pb.finish();

    if let Some(log) = generation_log {
        log.into_inner()
            .expect("not poisoned")
            .finish("NOT_GENERATED.txt")?;
    }

    println!("all done");
    Ok(())
}
