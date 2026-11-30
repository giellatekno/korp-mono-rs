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
port of hfst. What was tried is logged in `GENERATION_LOG.txt`, and the word
forms that couldn't be generated are listed in `NOT_GENERATED.txt`.

This used to be a separate program, `korp-mono-fill-gen`, that was run after
`korp-mono` and replaced `[[[GEN:…]]]` placeholders. With `--no-fill-gen`,
nothing is generated, and those placeholders (without the base64 part) are
left as the lemmas.
