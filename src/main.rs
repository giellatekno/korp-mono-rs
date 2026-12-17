mod analysed;
mod korp_mono;
mod lemma;
mod logging;
mod parse_year;
mod process_sentence;

use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use clap::{Parser, ValueEnum};
use gtcorpusutil::{AnalysedFilePath, KorpMonoFilePath, Root};
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use rayon::prelude::*;

use crate::analysed::{AnalysedDocument, header};
use crate::korp_mono::KorpMonoFile;
use crate::lemma::{Fst, GenStatus, GeneratingLemmatizer, GeneratorPool, NoGeneration};
use crate::logging::columns;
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

    /// The file to write the log to. If not given, it is korp-mono-LANG.log
    /// in the current directory.
    ///
    /// It has everything: how the run went, the lemmas that were and weren't
    /// generated, and the metadata Korp uses that the documents lack (see the
    /// readme). Its directory is created if it doesn't exist, and if the file
    /// exists, it is overwritten.
    #[arg(long)]
    log_file: Option<PathBuf>,

    /// Only run for these files.
    files: Option<Vec<PathBuf>>,
}

/// Convert one analysed file, and write the korp_mono file. Returns what
/// was done to generate lemmas, and what the document's metadata lacks.
fn convert_file(
    analysed_file: AnalysedFilePath,
    generators: Option<&GeneratorPool>,
) -> anyhow::Result<(Vec<GenStatus>, Vec<header::Warning>)> {
    let doc = AnalysedDocument::open(&analysed_file.to_path_buf())?;
    let warnings = doc
        .header
        .warnings(|code| !korp_mono::genre_map(code).is_empty());
    let (korp_mono_file, statuses) = match generators {
        Some(pool) => pool.with(|generator| {
            let mut lemmatizer = GeneratingLemmatizer::new(generator);
            let file = KorpMonoFile::from_analysed(doc, &mut lemmatizer)?;
            anyhow::Ok((file, lemmatizer.statuses))
        })?,
        None => (KorpMonoFile::from_analysed(doc, &mut NoGeneration)?, vec![]),
    };
    write_korpmono_file(&KorpMonoFilePath::from(analysed_file), &korp_mono_file)?;
    Ok((statuses, warnings))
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

/// Counts how it went, for the summary at the end.
#[derive(Default)]
struct Counts {
    converted: u64,
    generated: u64,
    not_generated: u64,
    /// Documents that lack some metadata.
    lacking_metadata: u64,
    /// How many documents lack each metadata field.
    per_field: BTreeMap<&'static str, u64>,
}

/// Log what was done to generate lemmas in the document at `path`, and what
/// its metadata lacks, and count it.
fn log_converted(
    path: &str,
    statuses: &[GenStatus],
    warnings: &[header::Warning],
    counts: &Mutex<Counts>,
) {
    let mut generated = 0;
    for status in statuses {
        let attempts: Vec<&str> = status.attempts.iter().map(|a| a.input.as_str()).collect();
        let attempts = attempts.join(" | ");
        let (word_form, msd) = (&status.word_form, &status.original_msd);
        // only the last attempt can be a success
        match status.attempts.last().filter(|a| a.is_success()) {
            Some(attempt) => {
                generated += 1;
                let lemmas = attempt.result.join(" | ");
                let line = columns([word_form, msd, &attempts, &lemmas, path]);
                tracing::info!(target: logging::GEN_OK, "{line}");
            }
            None => {
                let line = columns([word_form, msd, &attempts, path]);
                tracing::warn!(target: logging::GEN_FAIL, "{line}");
            }
        }
    }
    for warning in warnings {
        let line = columns([warning.field, &warning.problem, path]);
        tracing::warn!(target: logging::META, "{line}");
    }

    let mut counts = counts.lock().expect("not poisoned");
    counts.converted += 1;
    counts.generated += generated;
    counts.not_generated += statuses.len() as u64 - generated;
    counts.lacking_metadata += u64::from(!warnings.is_empty());
    for warning in warnings {
        *counts.per_field.entry(warning.field).or_insert(0) += 1;
    }
}

fn log_summary(counts: &Counts, nerrors: u64, generating: bool) {
    tracing::info!(
        target: logging::SUMMARY,
        "files: {} converted, {nerrors} failed",
        counts.converted
    );
    if generating {
        tracing::info!(
            target: logging::SUMMARY,
            "lemmas: {} to generate, {} generated, {} failed",
            counts.generated + counts.not_generated,
            counts.generated,
            counts.not_generated
        );
    }
    if counts.lacking_metadata == 0 {
        tracing::info!(target: logging::SUMMARY, "metadata: nothing missing");
    } else {
        let fields: Vec<String> = counts
            .per_field
            .iter()
            .map(|(field, n)| format!("{field}: {n}"))
            .collect();
        tracing::info!(
            target: logging::SUMMARY,
            "metadata: {} documents lack some ({})",
            counts.lacking_metadata,
            fields.join(", ")
        );
    }
}

/// Is `path` in the `hist/` directory of an analysed/ directory
/// (`corpus-xxx/analysed/hist/…`)? It has texts in a historical orthography,
/// with its own genre directories (hist/facta, hist/news, …). They go into
/// a Korp of their own, made by another tool (gen-altorth-korps in the
/// korp repo), so they are skipped here.
fn is_hist(path: &Path) -> bool {
    let components: Vec<_> = path.components().map(|c| c.as_os_str()).collect();
    components.windows(3).any(|w| {
        w[0].to_str().is_some_and(|s| s.starts_with("corpus-")) && w[1] == "analysed" && w[2] == "hist"
    })
}

fn determine_root_and_files(
    root: Option<PathBuf>,
    files: Option<Vec<PathBuf>>,
    skip_open: bool,
    skip_closed: bool,
    lang: &str,
) -> anyhow::Result<(Root, Vec<AnalysedFilePath>, Vec<walkdir::Error>)> {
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
    // a directory or file that can't be read while listing: as much a
    // failure as a file that can't be read
    let mut errors = vec![];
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
                Ok(file) if is_hist(&file.to_path_buf()) => {}
                Ok(file) => files.push(file),
                Err(e) => errors.push(e),
            }
        }
    }
    Ok((root, files, errors))
}

fn main() -> ExitCode {
    let args = Args::parse();
    // hidden until there are files to process
    let progress = ProgressBar::hidden();
    let log_file = args
        .log_file
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("korp-mono-{}.log", args.language)));
    if let Err(e) = logging::init(&log_file, progress.clone()) {
        eprintln!("error: {e:#}");
        return ExitCode::FAILURE;
    }
    tracing::info!(target: logging::RUN, "logging to {}", log_file.display());

    match run(args, &progress) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(target: logging::ERROR, "{}", columns([&format!("{e:#}")]));
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args, progress: &ProgressBar) -> anyhow::Result<()> {
    let Args {
        language: lang,
        skip_section: skip_sections,
        root,
        no_fill_gen,
        generator_fst,
        log_file: _,
        files,
    } = args;

    let skip_open = skip_sections.contains(&Section::Open);
    let skip_closed = skip_sections.contains(&Section::Closed);
    let sections = match (skip_open, skip_closed) {
        (false, false) => "both open and closed",
        (false, true) => "only open - closed skipped",
        (true, false) => "only closed - open skipped",
        (true, true) => anyhow::bail!(
            "both `--skip-section open` and `--skip-section closed` given. nothing to process, aborting"
        ),
    };

    let generators = if no_fill_gen {
        None
    } else {
        let path = generator_fst
            .or_else(|| gtcorpusutil::find_lang_resource(&lang, "generator-gt-norm.hfstol"))
            .ok_or_else(|| anyhow::anyhow!("no generator-gt-norm.hfstol found for lang {lang}"))?;
        tracing::info!(target: logging::RUN, "loading generator {}", path.display());
        Some(GeneratorPool::new(Fst::load(&path)?))
    };

    let (root, files, listing_errors) =
        determine_root_and_files(root, files, skip_open, skip_closed, &lang)?;
    for e in &listing_errors {
        let line = columns([&format!("can't list the analysed files: {e}")]);
        tracing::error!(target: logging::ERROR, "{line}");
    }

    let nfiles = files.len();
    tracing::info!(target: logging::RUN, "{lang} ({sections}): {nfiles} files to process");

    let counts = Mutex::new(Counts::default());
    let nerrors = AtomicU64::new(listing_errors.len() as u64);
    progress.set_length(nfiles as u64);
    progress.set_style(ProgressStyle::with_template("{wide_bar} {pos}/{len} {msg}").unwrap());
    progress.set_message(format!("{} errors", nerrors.load(Ordering::Relaxed)));
    progress.set_draw_target(ProgressDrawTarget::stderr());

    files.into_par_iter().for_each(|file| {
        let path = file.to_path_buf();
        // in the log: corpus-xxx/analysed/…
        let path = path.strip_prefix(root.as_path()).unwrap_or(&path);
        let path = path.display().to_string();
        match convert_file(file, generators.as_ref()) {
            Ok((statuses, warnings)) => log_converted(&path, &statuses, &warnings, &counts),
            Err(e) => {
                let n = nerrors.fetch_add(1, Ordering::Relaxed) + 1;
                progress.set_message(format!("{n} errors"));
                let line = columns([&format!("{e:#}"), &path]);
                tracing::error!(target: logging::ERROR, "{line}");
            }
        }
        progress.inc(1);
    });
    progress.finish();
    // Leave the finished bar on a line of its own, and don't draw it again
    // below the summary.
    if !progress.is_hidden() {
        eprintln!();
    }
    progress.set_draw_target(ProgressDrawTarget::hidden());

    let nerrors = nerrors.into_inner();
    let counts = counts.into_inner().expect("not poisoned");
    log_summary(&counts, nerrors, generators.is_some());

    // a file that fails is unexpected (it can't be read, or isn't the
    // JSONL cloudanalysis writes), so it fails the run
    if nerrors > 0 {
        anyhow::bail!("{nerrors} of {} files failed (see above)", nfiles + listing_errors.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_hist;
    use std::path::Path;

    #[test]
    fn hist() {
        assert!(is_hist(Path::new("/g/corpus-sme/analysed/hist/news/x.html.jsonl")));
        assert!(!is_hist(Path::new("/g/corpus-sme/analysed/news/hist/x.html.jsonl")));
        assert!(!is_hist(Path::new("/g/corpus-sme/analysed/news/x.html.jsonl")));
        assert!(!is_hist(Path::new("/hist/corpus-sme/analysed/facta/x.jsonl")));
    }
}
