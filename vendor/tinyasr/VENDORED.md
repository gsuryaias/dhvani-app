# TinyASR, copied into Dhvani

| | |
|---|---|
| Source | https://github.com/dkaraush/tinyasr |
| Commit | `39021c5372df3d311c9968583c60331e03ab097b` (library version 10) |
| Copied | 2026-12-27. The changes below were made on 27 and 28 December 2026 by Dhvani's authors |
| Licence | GPL-3.0-or-later (`LICENSE`). No exception to it is used. Upstream added one for app stores on 28 December 2026 (`LICENSE-EXCEPTION.md`), after this copy |

The 25 files `src/`, `include/`, `Cargo.toml`, `README.md` and `LICENSE` are byte for byte as upstream has them,
except where the table below says otherwise.
The repository is never cloned into the project: it carries the models and is about 2 GB. The crate on crates.io
(0.1.0) is older and lacks one-language decoding and dictionary words.

The root `Cargo.toml` builds it, excluded from the workspace, so the `[profile]` and `[workspace]` settings in its
own manifest do not apply. One dead-code warning (`code0` in `src/model.rs`) comes from upstream and is left alone.

## Our changes

| What | Why | On a newer version |
|---|---|---|
| Added `VENDORED.md` | this record | keep, and update the table above |
| Added `rustfmt.toml` | `cargo fmt --all` would rewrite 24 upstream files | keep |
| `src/file.rs`: a piece with a stretch of speech of 0.5 s or more that no word is within 0.25 s of is decoded again greedily, and the words that leave less uncovered are kept (`STRETCH`, `NEAR`, `Transcription::unheard`) | The beam search (4) gave nothing or part for some pieces and the loop skipped them. FLEURS dev joined into recordings of a minute, word error without and with: Telugu 30.3 and 23.1%, Hindi 18.6 and 12.6%, English 9.5 and 9.2%; three Hindi clips that came out empty no longer do. It does not recover every loss: stretches of up to 19 words are still missing | drop it if upstream no longer loses them: `dhvani-cli eval long-en long-te long-hi` without it. Else add the three pieces again after the first `words(..)` of a piece |
| `src/text.rs`: `drop_stray_quotes`, called from `src/file.rs` for Telugu alone, on the words of each decode: a `'` right after a sentence mark goes unless a `'` is waiting to be closed, counted across pieces. `src/lib.rs`: `without_stray_quotes`, so Dhvani's tests reach it | The Telugu block writes a lone `'` (piece 2020) after the full stop of nearly every utterance: 262 of 311 FLEURS dev clips ended `.'`. It also hid the full stop from `is_end`, which then added a second one and missed the cut in long recordings. Of 579 seen in the decodes of the Telugu sets, all follow a sentence mark, 556 at the end of the decode and 23 after an earlier sentence in it. Neither mode nor the demo removes it (`balance_quotes` pairs only « ») | drop it if upstream no longer writes it: `scripts/checks/accuracy/15-punctuation.sh` without it. Else call it again after each `words(..)` in `file.rs`, and keep the count after `ws.truncate(keep)` |
| `src/file.rs`, `src/text.rs` (`Joint`): when a piece is cut between two different words and the next piece gives the first of them again at its start, that copy is dropped. `src/lib.rs`: `repeats_at_joint`, for Dhvani's tests | The next piece re-decodes its left context and may date the word before the cut just after it, so it is taken twice: "देता है है कि" in one minute-long recording, "के साथ साथ आने" in another. It happens with and without the second decoding. A word the earlier piece heard on both sides of the cut stays | drop it if upstream no longer doubles: `dhvani-cli eval long-hi` without it. Else add the two hunks of `next_here` again |
| `src/context.rs`, `src/model.rs`, `src/lib.rs`: `Models::phrase_lengths`, how many word pieces each spelling of a phrase takes; the spellings moved into `variants` for it | Dhvani tells the user which dictionary entries have no effect and why. No change to decoding | add the function again; `lengths` must try the spellings `from_phrases` tries |

A change to an upstream file gets its own commit and its own line above: what, why, how to redo it.

## Updating

Updating is its own task.

1. Fetch the files listed above at the new commit, without cloning, into an empty folder outside the project.
2. Replace the files here, keeping `VENDORED.md` and `rustfmt.toml`, and redo the changes listed above.
3. Put the new commit and date in this file. Check the model revision in
   `assets/models.toml`.
4. Run `scripts/verify.sh engine` and `accuracy`, and compare with the baselines.
