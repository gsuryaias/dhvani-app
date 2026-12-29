#!/bin/bash
# timeout: 600
# No word is written twice in a row where it was said once, in the Hindi FLEURS clips joined into recordings of a
# minute. The engine decodes those in pieces, and one cut gave a word to both sides of it. Prove: the first written
# word of every recording is written twice.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"

status=0
"$DHVANI_CLI" eval long-hi --testsets "$TESTSETS" --outputs "$CHECK_TMP/outputs" \
  >/dev/null 2>"$CHECK_TMP/eval.err" || status=$?
[ "$status" = 77 ] && blocked "$(tail -n 1 "$CHECK_TMP/eval.err")"
[ "$status" = 0 ] || die "eval exited $status: $(tail -n 1 "$CHECK_TMP/eval.err")"

spoil=0
breaking && spoil=1
# Columns: set, language, recording, expected, written. Only ids and counts are printed.
read -r recordings doubled where < <(awk -F '\t' -v spoil="$spoil" '
  function bare(word) { gsub(/[.,?!:;"()]|।|॥|…/, "", word); return tolower(word) }
  function pairs(text, count,   n, words, i, one) {
    n = split(text, words, " ")
    for (i = 2; i <= n; i++) { one = bare(words[i - 1]); if (one != "" && one == bare(words[i])) count[one]++ }
  }
  NR > 1 {
    written = $5
    if (spoil) { split(written, first, " "); written = first[1] " " written }
    split("", said); split("", got)
    pairs($4, said); pairs(written, got)
    for (word in got) if (got[word] > said[word]) { extra += got[word] - said[word]; where = where $3 "," }
    recordings++
  }
  END { print recordings + 0, extra + 0, (where == "" ? "-" : where) }' "$CHECK_TMP/outputs")

metric recordings "$recordings"
metric doubled "$doubled"
[ "${recordings:-0}" -ge 30 ] || die "only ${recordings:-0} recordings were written out"
[ "$doubled" = 0 ] || fail "$doubled words written twice that were said once, in ${where%,}"
ok "no word of $recordings minute-long recordings was written twice"
