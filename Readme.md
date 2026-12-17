# korp-mono-rs

Turn analysed jsonl files found in a `corpus-XXX/analysed` directory
(written by the cloudanalysis runner)
into vrt xml files saved to the `corpus-XXX/korp_mono` directory.

This is a rewrite of the `korp_mono.py` script in corpustools, for
speed.


# Lemmas of compounds and derivations

When the analyser has put a word together (a compound or derivation, a reading
with sub-readings), the lemma in the analysis is only that of the last part.
The lemma of the whole word is generated with the generator fst of the
language (`generator-gt-norm.hfstol`, or `--generator-fst`), using the rust
port of hfst. What was tried is logged, see below.

This used to be a separate program, `korp-mono-fill-gen`, that was run after
`korp-mono` and replaced `[[[GEN:…]]]` placeholders. With `--no-fill-gen`,
nothing is generated, and those placeholders (without the base64 part) are
left as the lemmas.


# The log

Everything is logged to one file: the one given with `--log-file`, or
`korp-mono-LANG.log` (e.g. `korp-mono-sme.log`) in the current directory. If
the file exists, it is overwritten. Each line is

    DATETIME  CATEGORY  …

separated by tabs, where the rest of the columns depend on the category:

| category   | columns (from column 3)                         | what                                                     |
|------------|-------------------------------------------------|----------------------------------------------------------|
| `run`      | message                                         | what is being run                                        |
| `gen-ok`   | word form, original msd, attempts, lemmas, path | a lemma was generated                                    |
| `gen-fail` | word form, original msd, attempts, path         | no lemma could be generated (the word form is used)      |
| `meta`     | field, problem, path                            | the document lacks metadata that Korp uses               |
| `error`    | message, path (if it's about a file)            | something failed. If a file fails, the exit status is 1  |
| `summary`  | message                                         | counts, at the end                                       |

The terminal only shows `run`, `error` and `summary`. Files are processed in
parallel, so lines about different files are mixed. Paths are relative to the
directory with the corpora.

There is a `gen-ok` or `gen-fail` line each time a compound or derivation that
the analyser put together is found. Other words aren't logged, as their lemma
is in the analysis. For example (one line in the log):

    2026-12-17T11:10:42  gen-fail  hevosneuvoi
        hevonen+N+Cmp/SgNom+Cmp#neuvo+N+Pl+Dial/Por+Par
        hevonen+N+Cmp/SgNom+Cmp#neuvo+N+Sg+Dial/Por+Par
        corpus-fkv/analysed/…

- The *original msd* (morphosyntactic description) has the lemma and all the
  tags of each part, from the analysis.
- The *attempts* are the inputs that were sent to the generator, in order,
  separated by ` | `. For `gen-ok`, the last one is the one that worked.
- The *lemmas* are what the generator gave back, also separated by ` | `. The
  first one is used.

## Useful one-liners

Since the logfile is tab-separated, grepping for `<tab> category <tab>` picks
only that category. Note that in bash and zsh, `$'\t'` has to be used to find
tabs. (`rg` works better as a `grep`-alternative, e.g. `rg "\tgen-fail\t" ...`
works fine).

```bash
# generation failures: all unique
grep $'\tgen-fail\t' korp-mono-sme.log | cut -f3- | sed 's,/analysed/,/converted/,;s/\.jsonl$/.xml/' | sort | uniq

# generation failures: all unique, no file paths (cut only fields 3,4,5)
grep $'\tgen-fail\t' korp-mono-sme.log | cut -f3-5 | sed 's,/analysed/,/converted/,;s/\.jsonl$/.xml/' | sort | uniq

# metadata: documents missing title
grep $'\tmeta\ttitle\t' korp-mono-sme.log | cut -f5 | sed 's,/analysed/,/converted/,;s/\.jsonl$/.xml/' | sort

# metadata: documents missing year
grep $'\tmeta\tyear\t' korp-mono-sme.log | cut -f5 | sed 's,/analysed/,/converted/,;s/\.jsonl$/.xml/'| sort
```
