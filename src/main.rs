mod analysed;
mod korp_mono;
mod lemma;
mod parse_year;
mod process_sentence;

use std::collections::HashMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use clap::{Parser, ValueEnum};
use gtcorpusutil::{AnalysedFilePath, KorpMonoFilePath, Root};
use indicatif::{ProgressBar, ProgressStyle};
use rayon::prelude::*;

use crate::analysed::{AnalysedDocument, header};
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

    /// Where to write the logs: GENERATION_LOG.txt and NOT_GENERATED.txt
    /// (the lemmas that couldn't be generated), and METADATA_WARNINGS.txt
    /// (the metadata Korp uses that the documents lack). Created if it
    /// doesn't exist.
    #[arg(long, default_value = ".")]
    log_dir: PathBuf,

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

/// Keeps the generation log (GENERATION_LOG.txt), and counts how it went.
struct GenerationLog {
    log: BufWriter<std::fs::File>,
    occurrences: u64,
    successes: u64,
    not_found: HashMap<String, u64>,
}

impl GenerationLog {
    fn create(path: &Path) -> anyhow::Result<Self> {
        let file = std::fs::File::create(path).with_context(|| {
            format!("can't open generation log file ({}) for writing", path.display())
        })?;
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
    fn finish(mut self, not_generated_path: &Path) -> anyhow::Result<()> {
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
        println!(
            "Forms that could not be generated written to {}",
            not_generated_path.display()
        );
        Ok(())
    }
}

/// Keeps METADATA_WARNINGS.txt: per document, the metadata Korp uses that
/// it lacks (one line per field: path, field, problem), and counts them per
/// field.
struct MetadataLog {
    log: BufWriter<std::fs::File>,
    documents: u64,
    per_field: std::collections::BTreeMap<&'static str, u64>,
}

impl MetadataLog {
    fn create(path: &Path) -> anyhow::Result<Self> {
        let file = std::fs::File::create(path)
            .with_context(|| format!("can't open {} for writing", path.display()))?;
        Ok(Self {
            log: BufWriter::new(file),
            documents: 0,
            per_field: Default::default(),
        })
    }

    fn add(&mut self, path: &Path, warnings: &[header::Warning]) -> std::io::Result<()> {
        if warnings.is_empty() {
            return Ok(());
        }
        self.documents += 1;
        for warning in warnings {
            writeln!(self.log, "{}\t{}\t{}", path.display(), warning.field, warning.problem)?;
            *self.per_field.entry(warning.field).or_insert(0) += 1;
        }
        Ok(())
    }

    fn finish(mut self, path: &Path) -> anyhow::Result<()> {
        self.log.flush()?;
        if self.documents == 0 {
            println!("metadata: nothing missing");
            return Ok(());
        }
        let fields: Vec<String> = self
            .per_field
            .iter()
            .map(|(field, n)| format!("{field}: {n}"))
            .collect();
        println!(
            "metadata: {} documents lack some ({}), written to {}",
            self.documents,
            fields.join(", "),
            path.display()
        );
        Ok(())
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

fn main() -> anyhow::Result<()> {
    let Args {
        language: lang,
        skip_section: skip_sections,
        root,
        no_fill_gen,
        generator_fst,
        log_dir,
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

    let (_root, files, listing_errors) =
        determine_root_and_files(root, files, skip_open, skip_closed, &lang)?;
    for e in &listing_errors {
        eprintln!("error: can't list the analysed files: {e}");
    }
    std::fs::create_dir_all(&log_dir)
        .with_context(|| format!("can't create the log directory {}", log_dir.display()))?;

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
        Some(_) => Some(Mutex::new(GenerationLog::create(&log_dir.join("GENERATION_LOG.txt"))?)),
        None => None,
    };

    let metadata_log = Mutex::new(MetadataLog::create(&log_dir.join("METADATA_WARNINGS.txt"))?);

    // (pb.println prints nothing when the bar is hidden, e.g. when the
    // output isn't a terminal, so errors are printed with pb.suspend)
    let pb = ProgressBar::new(nfiles as u64);
    let nerrors = AtomicU64::new(listing_errors.len() as u64);
    pb.set_style(ProgressStyle::with_template("{wide_bar} {pos}/{len} {msg}").unwrap());
    pb.set_message(format!("{} errors", nerrors.load(Ordering::Relaxed)));

    files.into_par_iter().for_each(|file| {
        let path = file.to_path_buf();
        match convert_file(file, generators.as_ref()) {
            Ok((statuses, warnings)) => {
                if let Err(e) = metadata_log.lock().expect("not poisoned").add(&path, &warnings) {
                    pb.suspend(|| eprintln!("can't write to the metadata log: {e}"));
                }
                if let Some(log) = &generation_log {
                    let mut log = log.lock().expect("not poisoned");
                    if let Err(e) = log.add(statuses) {
                        pb.suspend(|| eprintln!("can't write to generation log: {e}"));
                    }
                }
            }
            Err(e) => {
                let n = nerrors.fetch_add(1, Ordering::Relaxed) + 1;
                pb.set_message(format!("{n} errors"));
                pb.suspend(|| eprintln!("{}: {e:#}", path.display()));
            }
        }
        pb.inc(1);
    });
    pb.finish();

    if let Some(log) = generation_log {
        log.into_inner()
            .expect("not poisoned")
            .finish(&log_dir.join("NOT_GENERATED.txt"))?;
    }
    metadata_log
        .into_inner()
        .expect("not poisoned")
        .finish(&log_dir.join("METADATA_WARNINGS.txt"))?;

    // a file that fails is unexpected (it can't be read, or isn't the
    // JSONL cloudanalysis writes), so it fails the run
    let nerrors = nerrors.into_inner();
    if nerrors > 0 {
        anyhow::bail!("{nerrors} of {} files failed (see above)", nfiles + listing_errors.len());
    }
    println!("all done");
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
