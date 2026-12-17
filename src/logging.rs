//! The log of a run: one file (`--log-file`), with one line per event.
//!
//! A line is `DATETIME<tab>CATEGORY<tab>…`, where the rest depends on the
//! category (see the constants below, and the readme). It's made to be read
//! by humans, and to be used with `grep`, `cut`, `sort` and so on, so the
//! columns are separated by tabs, and never contain a tab or a newline
//! themselves (see [`columns`]).
//!
//! The events are ordinary `tracing` events, with the category as target:
//!
//! ```not_rust
//! tracing::info!(target: logging::RUN, "loading generator {path}");
//! ```
//!
//! The terminal gets them too, except the many that are about the corpus and
//! the generator rather than about the run ([`GEN_OK`], [`GEN_FAIL`], [`META`]).

use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

use anyhow::Context;
use indicatif::ProgressBar;
use tracing::{Event, Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, filter_fn};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::{ChronoLocal, FormatTime};
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, MakeWriter};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

/// What is being run. Columns: message
pub const RUN: &str = "run";
/// Something failed. Columns: message, and the path if it's about a file
pub const ERROR: &str = "error";
/// Counts, at the end. Columns: message
pub const SUMMARY: &str = "summary";
/// A lemma was generated. Columns: word form, original msd, attempts,
/// lemma(s), path
pub const GEN_OK: &str = "gen-ok";
/// A lemma couldn't be generated. Columns: word form, original msd,
/// attempts, path
pub const GEN_FAIL: &str = "gen-fail";
/// Metadata that Korp uses is missing. Columns: field, problem, path
pub const META: &str = "meta";

/// Join columns with tabs. Tabs and newlines inside a column become spaces,
/// so that an event is always one line, with the expected columns.
pub fn columns<const N: usize>(columns: [&str; N]) -> String {
    columns
        .map(|column| column.trim().replace(['\t', '\n', '\r'], " "))
        .join("\t")
}

/// Start logging to the file at `path` (overwritten if it exists, and its
/// directory is created if it doesn't), and to the terminal, without
/// disturbing `progress`.
pub fn init(path: &Path, progress: ProgressBar) -> anyhow::Result<()> {
    // (the parent of a bare file name is "", which create_dir_all accepts)
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("can't create the log directory {}", dir.display()))?;
    }
    let file = File::create(path)
        .with_context(|| format!("can't open the log file {} for writing", path.display()))?;

    // Not buffered: each event is one write, so nothing is lost if the
    // program is stopped, and the log can be followed with `tail -f`.
    let to_file = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .event_format(LogLine {
            time: ChronoLocal::new("%Y-%m-%dT%H:%M:%S".to_string()),
        })
        .with_writer(Mutex::new(file))
        .with_filter(LevelFilter::INFO);
    let to_terminal = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .event_format(TerminalLine)
        .with_writer(Terminal { progress })
        .with_filter(filter_fn(|meta| {
            !matches!(meta.target(), GEN_OK | GEN_FAIL | META)
        }))
        .with_filter(LevelFilter::INFO);
    tracing_subscriber::registry()
        .with(to_file)
        .with(to_terminal)
        .try_init()?;
    Ok(())
}

/// `DATETIME<tab>CATEGORY<tab>message`
struct LogLine<T> {
    time: T,
}

impl<S, N, T> FormatEvent<S, N> for LogLine<T>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
    T: FormatTime,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        self.time.format_time(&mut writer)?;
        write!(writer, "\t{}\t", event.metadata().target())?;
        ctx.format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

/// Just the message, with `error: ` in front of errors.
struct TerminalLine;

impl<S, N> FormatEvent<S, N> for TerminalLine
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        if event.metadata().target() == ERROR {
            write!(writer, "error: ")?;
        }
        ctx.format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

/// Writes errors to stderr and the rest to stdout, with the progress bar out
/// of the way.
struct Terminal {
    progress: ProgressBar,
}

struct TerminalWriter<'a> {
    progress: &'a ProgressBar,
    is_error: bool,
}

impl<'a> MakeWriter<'a> for Terminal {
    type Writer = TerminalWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        TerminalWriter {
            progress: &self.progress,
            is_error: false,
        }
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        TerminalWriter {
            progress: &self.progress,
            is_error: meta.target() == ERROR,
        }
    }
}

impl Write for TerminalWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // (ProgressBar::println prints nothing when the bar is hidden, e.g.
        // when the output isn't a terminal)
        self.progress.suspend(|| {
            if self.is_error {
                io::stderr().write_all(buf)
            } else {
                io::stdout().write_all(buf)
            }
        })?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn columns_stay_on_one_line() {
        assert_eq!(columns(["a\tb", " c\nd ", "e"]), "a b\tc d\te");
    }

    #[test]
    fn log_line() {
        struct FixedTime;
        impl FormatTime for FixedTime {
            fn format_time(&self, w: &mut Writer<'_>) -> fmt::Result {
                write!(w, "2026-12-17T11:10:42")
            }
        }
        #[derive(Clone, Default)]
        struct Buffer(Arc<Mutex<Vec<u8>>>);
        impl Write for Buffer {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().write(buf)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let buffer = Buffer::default();
        let writer = buffer.clone();
        let layer = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .event_format(LogLine { time: FixedTime })
            .with_writer(move || writer.clone());
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            // (a bare META would be the static of that name inside the macro)
            tracing::info!(target: super::META, "{}", columns(["year", "missing", "corpus-sme/ä.jsonl"]));
        });
        assert_eq!(
            String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap(),
            "2026-12-17T11:10:42\tmeta\tyear\tmissing\tcorpus-sme/ä.jsonl\n"
        );
    }
}
