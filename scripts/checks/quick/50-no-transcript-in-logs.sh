#!/bin/bash
# What the user said cannot reach a log. Only the files listed in rust-scan.pl
# may call reveal(), and in those nothing that logs, prints, panics, makes an
# error or writes a file is handed it, directly or through a name that was given
# it in the same function: let, for, =, push_str, a closure's argument, a match
# arm that binds everything. Spoken has no Display and no derived Debug.
# dhvani-cli may print! transcripts and write them to result files, that is its
# job. Test code is left alone.
# It does not follow the words into another function, a struct field or a pattern
# that takes a value apart, and it cannot see an error type whose name does not
# end in Error. write! counts as printing whatever it writes into: fill a buffer
# with push_str. Review covers the rest.
# The settings window keeps the words in its drawn page, which no name tells: in its files, and in those that lay
# a page out and paint it, whatever logs, prints or panics may be handed fixed words and `error` only. Of the
# window's files only words.rs may call reveal().
# timeout: 120
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
make_tmp
cd "$DHVANI_ROOT"
git grep -q --untracked -E 'struct[[:space:]]+Spoken([^A-Za-z0-9_]|$)' -- 'crates/' 2>/dev/null ||
  blocked "the Spoken type does not exist yet"
if breaking; then
  copy_checkout "$CHECK_TMP/copy"
  SPOIL_DIR=$CHECK_TMP/copy
  # In a file that may not reveal at all.
  printf '\nfn dhvani_planted(spoken: &Spoken) {\n    tracing::info!(\n        "heard {}",\n        spoken.reveal()\n    );\n}\nimpl std::fmt::Display for Spoken {}\n' \
    >>"$(planted_file)"
  # In a file that may: each way of letting the words out.
  [ -f "$SPOIL_DIR/crates/core/src/text/mod.rs" ] || die "no file that may reveal to plant in"
  cat >>"$SPOIL_DIR/crates/core/src/text/mod.rs" <<'PLANT'

fn dhvani_planted_ways(s: &Spoken, out: &mut String) {
    common::note(s.reveal());
    writeln!(out, "{}", s.reveal()).ok();
    log!(Level::Info, "{}", s.reveal());
    panic!("{}", s.reveal());
    std::fs::read("x").expect(s.reveal());
    let heard = s.reveal().to_owned();
    tracing::warn!("{heard}");
    let again = format!("[{heard}]");
    eprintln!("{}", again);
}

fn dhvani_planted_more(s: &Spoken, path: &Path) -> Result<(), InsertError> {
    let mut line = String::new();
    line.push_str(s.reveal());
    tracing::info!("{line}");
    s.reveal().split(' ').for_each(|piece| log::debug!("{piece}"));
    match s.reveal() {
        everything => trace!("{everything}"),
    }
    std::fs::write(path, s.reveal()).ok();
    Err(InsertError::Clipboard(format!("lost {}", s.reveal())))
}

fn dhvani_planted_later(s: &Spoken, out: &mut Out, n: usize) -> Result<(), String> {
    match s.reveal() {
        "" => {}
        anything => log::trace!("{anything}"),
    }
    s.reveal().split(' ').fold(0, |count, part| {
        eprint!("{part}");
        count
    });
    out.write_fmt(format_args!("{}", s.reveal())).ok();
    s.reveal().split(' ').for_each(&|word| out.note(word));
    let both = s.reveal().to_owned() + if n == 0 { "" } else { "." };
    log::info!("{both}");
    Err(s.reveal().into())
}
PLANT
  # The words kept in a closure's answer.
  cat >>"$SPOIL_DIR/crates/core/src/text/mod.rs" <<'PLANT'

fn dhvani_planted_maybe(maybe: Option<&Spoken>) {
    let held = maybe.map_or("", |w| w.reveal());
    tracing::error!("{held}");
}
PLANT
  # The settings window: its words logged by name, the page it draws, and a reveal() outside its words.rs.
  window=$SPOIL_DIR/crates/platform/src/mac/settings.rs
  [ -f "$window" ] && [ -f "${window%.rs}/words.rs" ] || die "the settings window is not where it was"
  cat >>"$window" <<'PLANT'

fn dhvani_planted_box(words: &str) {
    tracing::info!("{words}");
}
fn dhvani_planted_page(scene: &Scene) {
    let said = scene.texts().join(". ");
    log::trace!("page: {}", said);
}
fn dhvani_planted_scene(scene: &Scene) {
    eprintln!("{scene:?}");
}
fn dhvani_planted_reveal(said: &Spoken) {
    keep(said.reveal());
}
PLANT
  # What must not be flagged there: an error and fixed words.
  cat >"${window%.rs}/dhvani_fine.rs" <<'PLANT'
fn quiet(error: &str) {
    tracing::warn!(%error, "the window could not be painted: {error}");
    log::warn!("{}", error);
    let _ = bytes.first().expect("a picture has bytes");
}
PLANT
  # What must not be flagged: a number or a yes or no, and a name used elsewhere.
  cat >"$SPOIL_DIR/crates/core/src/text/dhvani_fine.rs" <<'PLANT'
fn counts(s: &Spoken) {
    debug_assert!(!s.reveal().starts_with(' '));
    tracing::info!(words = s.reveal().split(' ').count());
    let words = s.reveal();
    let _ = words;
    let same = s.reveal() == "yes";
    log::debug!("{same}");
    s.reveal().chars().for_each(|w| count(w));
    [1, 2].iter().for_each(|w| log::debug!("{w}"));
    send(s.reveal()).map_err(|failed| InsertError::Keys(failed));
}
fn elsewhere(words: usize) {
    tracing::info!("{words}");
}
PLANT
  # The files that lay the page out and paint it see the words too. The picture file may stand beside the window's
  # own files or beside the other windows'.
  mac=$SPOIL_DIR/crates/platform/src/mac
  picture=$mac/settings/picture.rs
  [ -f "$picture" ] || picture=$mac/picture.rs
  for painting in "$mac/draw.rs" "$mac/scene.rs" "$mac/sheet.rs" "$picture"; do
    [ -f "$painting" ] || die "a file that paints the page is not where it was: ${painting#"$SPOIL_DIR"/}"
    cat >>"$painting" <<'PLANT'

fn dhvani_planted_paint(scene: &Scene) {
    tracing::debug!("{:?}", scene.texts());
}
PLANT
  done
  # The painted page is written to a file in one place. Its words are not to be.
  cat >>"$mac/draw.rs" <<'PLANT'
fn dhvani_planted_file(to: &Path, scene: &Scene) {
    std::fs::write(to, scene.texts().join(" ")).ok();
}
PLANT
  git -C "$SPOIL_DIR" init -q
  cd "$SPOIL_DIR"
fi
git ls-files -z -co --exclude-standard -- 'crates/*.rs' | while IFS= read -r -d '' f; do
  if [ -f "$f" ]; then printf '%s\0' "$f"; fi
done >"$CHECK_TMP/files"
[ -s "$CHECK_TMP/files" ] || die "git listed no Rust files under crates/"
found=$(xargs -0 /usr/bin/perl "$DHVANI_CHECKS/rust-scan.pl" logs <"$CHECK_TMP/files") || die "the scan itself failed"
if breaking; then
  cd "$DHVANI_ROOT" # the copy is deleted on exit, with the shell inside it
  for planted in 'reveal() outside' 'transcript in info!' 'Spoken implements Display' 'transcript in note:' \
    'transcript in writeln!' 'transcript in log!' 'transcript in panic!' 'transcript in expect:' \
    'transcript in warn!' 'transcript in eprintln!' 'transcript in debug!' 'transcript in trace!' \
    'transcript in fs::write:' 'transcript in InsertError::Clipboard:' 'transcript in eprint!' \
    'transcript in write_fmt:' 'transcript in Err:' 'transcript in note: crates/core/src/text/mod.rs:'; do
    grep -qF "$planted" <<<"$found" || die "a planted mistake was missed: $planted"
  done
  if grep -q dhvani_fine <<<"$found"; then die "harmless code was flagged"; fi
  for planted in 'transcript in error!: crates/core/src/text/mod.rs:' \
    'more than an error in info!: crates/platform/src/mac/settings.rs:' \
    'more than an error in trace!: crates/platform/src/mac/settings.rs:' \
    'more than an error in eprintln!: crates/platform/src/mac/settings.rs:' \
    'reveal() outside the files that may call it: crates/platform/src/mac/settings.rs:'; do
    grep -qF "$planted" <<<"$found" || die "a planted mistake was missed: $planted"
  done
  for painting in "$mac/draw.rs" "$mac/scene.rs" "$mac/sheet.rs" "$picture"; do
    planted="more than an error in debug!: ${painting#"$SPOIL_DIR"/}:"
    grep -qF "$planted" <<<"$found" || die "a planted mistake was missed: $planted"
  done
  planted='more than an error in fs::write: crates/platform/src/mac/draw.rs:'
  grep -qF "$planted" <<<"$found" || die "a planted mistake was missed: $planted"
  # push_str, then the log: its own line, since info! is planted twice.
  [ "$(printf '%s\n' "$found" | grep -c 'transcript in info!')" -ge 3 ] ||
    die "a planted mistake was missed: the words through push_str or a value with =="
  [ "$(printf '%s\n' "$found" | grep -c 'transcript in note:')" -ge 2 ] ||
    die "a planted mistake was missed: a closure passed by reference"
  [ "$(printf '%s\n' "$found" | grep -c 'transcript in trace!')" -ge 2 ] ||
    die "a planted mistake was missed: a match arm that is not the first"
fi
if [ -n "$found" ]; then
  printf '%s\n' "$found" | head -n 20
  fail "what the user said can reach a log"
fi
ok "$(tr -cd '\0' <"$CHECK_TMP/files" | wc -c | tr -d ' ') files, no transcript is logged"
