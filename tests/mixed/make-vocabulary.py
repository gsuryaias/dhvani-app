"""Writes the word lists that the word rule in crates/asr/src/mixed ships with.

    python3 -I tests/mixed/make-vocabulary.py <testsets folder> <crates/asr/src/mixed>

vocabulary-te.txt, vocabulary-hi.txt: words of the language, which keep their own letters.
english-common.txt: everyday English words.
    All three from the sentences of FLEURS dev (google/fleurs, CC BY 4.0, scripts/fetch-testsets.sh)
    with an even number. Sentences with an odd number are what damage is measured on, so they never
    enter the lists.
english-words.bloom, english-names.bloom: Bloom filters of /usr/share/dict/words, which is
    Webster's Second International of 1934; its README says the copyright has lapsed. The first
    holds the words it writes in small letters, the second those it writes with a capital. Some
    are in both ("turkey"). 16 bits and 11 hashes a word,
    so about 1 in 2,000 words that are not in it pass. (At 10 bits, 1 in 120, four native words of
    the tuning speech passed as English and were destroyed.)
"""
import pathlib
import re
import sys
import unicodedata

HASHES = 11
BITS_A_WORD = 16

HEADER = """# Words of the language, which the word rule leaves in their own letters. Made by
# tests/mixed/make-vocabulary.py from the sentences with an even number of FLEURS dev
# (google/fleurs on Hugging Face, Conneau et al., CC BY 4.0).
"""


def words(text, block):
    text = unicodedata.normalize("NFC", text).replace("\u200c", "").replace("\u200d", "")
    if block[0] == 0x0900:
        # Hindi writes the same word with and without the dot below.
        text = unicodedata.normalize("NFC", unicodedata.normalize("NFD", text).replace("\u093c", ""))
    word = ""
    for c in text + " ":
        if block[0] <= ord(c) <= block[1] and c not in "\u0964\u0965\u0970" and not "\u0966" <= c <= "\u096f" \
                and not "\u0c66" <= c <= "\u0c6f":
            word += c
        elif word:
            yield word
            word = ""


def fnv1a(word):
    h = 0xCBF29CE484222325
    for byte in word.encode("ascii"):
        h = ((h ^ byte) * 0x100000001B3) % 2**64
    return h


def bloom(found):
    size = (len(found) * BITS_A_WORD + 7) // 8
    bits = bytearray(size)
    for word in found:
        h = fnv1a(word)
        low, high = h % 2**32, (h >> 32) | 1
        for i in range(HASHES):
            at = (low + i * high) % (size * 8)
            bits[at // 8] |= 1 << (at % 8)
    return bytes(bits)


def rows(testsets, folder):
    for line in (testsets / "fleurs/data" / folder / "dev.tsv").read_text(encoding="utf-8").splitlines():
        field = line.split("\t")
        if int(field[0]) % 2 == 0:
            yield field[2]


def main():
    testsets, out = map(pathlib.Path, sys.argv[1:3])
    for lang, folder, block in [("te", "te_in", (0x0C00, 0x0C7F)), ("hi", "hi_in", (0x0900, 0x097F))]:
        found = set()
        for text in rows(testsets, folder):
            found.update(words(text, block))
        target = out / f"vocabulary-{lang}.txt"
        target.write_text(HEADER + "".join(w + "\n" for w in sorted(found)), encoding="utf-8")
        print(lang, len(found), "words,", target.stat().st_size, "bytes")

    common = sorted({w for text in rows(testsets, "en_us") for w in re.findall("[a-z]+", text.lower()) if len(w) > 1})
    target = out / "english-common.txt"
    header = ("# Everyday English words. Made by tests/mixed/make-vocabulary.py from the sentences with an\n"
              "# even number of FLEURS dev English (google/fleurs on Hugging Face, Conneau et al., CC BY 4.0).\n")
    target.write_text(header + "".join(w + "\n" for w in common), encoding="utf-8")
    print("en common", len(common), "words,", target.stat().st_size, "bytes")

    listed = pathlib.Path("/usr/share/dict/words").read_text(encoding="utf-8").split()
    listed = [w for w in listed if len(w) > 1 and re.fullmatch("[A-Za-z]+", w)]
    small = {w for w in listed if w.islower()}
    names = {w.lower() for w in listed if not w.islower()}
    for name, found in (("english-words.bloom", small), ("english-names.bloom", names)):
        target = out / name
        target.write_bytes(bloom(sorted(found)))
        print(name, len(found), "words,", target.stat().st_size, "bytes")


main()
