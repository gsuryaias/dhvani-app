# The download page

One plain HTML file, filled with what is true of the files that are given out. What is published, and when, is
the owner's decision, each time.

| File | What it is |
|---|---|
| `page.html` | The page: layout A, with places to fill in. No script, no form, no font or picture from elsewhere |
| `site.toml` | What only the owner decides. The only file changed by hand |
| `card.png` | The picture that chat apps show with a link (a copy of `design/next/site-card.png`) |
| `icons/` | The three signs under the maker's name in the main README; the page draws its own |
| `../scripts/site.py` | Fills the page and writes `target/site/` |

## Making it

```bash
scripts/package-mac.sh      # the image, the source and SHA256SUMS.txt in target/package/
scripts/site.py             # target/site/index.html and card.png
```

`site.py` needs Python 3.11 or later (Homebrew's `python3`); with an older one it ends with 77. It takes the
version from `Cargo.toml`, the word errors from `tests/baselines/speech.tsv`, the size of the speech files from
`assets/models.toml`, the oldest macOS from the property list, and names, sizes and checksums from the files in
`target/package/`, which must agree with `SHA256SUMS.txt`. When a file is missing or different it stops and writes
nothing; what lies in `target/site/` is then from an earlier run. `--package`, `--config` and `--out` name other
places.

The page says **Draft** at the top while `repo` is empty, or while the default key in
`crates/core/src/contracts.rs` is not the right Option key, written in one of the forms that `site.py` reads
(`RIGHT_OPTION_FORMS`): another way of writing the same also stays a draft. A draft is not published.

`DHVANI_SITE_STAPLER` names a program that answers in place of `xcrun stapler`, for the checks. With it set,
`site.py` does not write `target/site/`.

| In `site.toml` | When |
|---|---|
| `mac_approved = true` | Apple has approved the app (`package-mac.sh --approved`). Refused unless `xcrun stapler validate` accepts the image, which asks Apple |
| `windows = "testing"` | A few people are trying the Windows version |
| `windows = "store"`, `store_url` | It is in the Microsoft Store. An unsigned Windows file never appears on the page |
| `repo`, `page_url` | The public repository and the page's address |
| `maker`, `maker_linkedin`, `maker_instagram`, `maker_x` | The name, and links to the maker's own pages, if the owner wants them |

## Before the first time

- Build the page once from the real package (`scripts/package-mac.sh`, then `scripts/site.py`) and read it, sizes
  and checksums included. Until then it has only been made from made-up files.
- The owner reads the Telugu and Hindi sentences on the page, or has them read.
- Somebody reads the source that will be published once from beginning to end: comments and test lists have only
  been searched by a program.
- One new public repository: the source on `main`, the releases, and the page on a branch of its own, `gh-pages`,
  which holds what `site.py` wrote, an empty `.nojekyll`, and nothing else.
- **Never a clone, a fork or a push from the development repository.** That carries its history, with names,
  addresses and test data. The public repository starts as a new folder **outside** it: `git init`, then in it
  `git config user.name Dhvani`, `git config user.email dhvani@example.com` and `git config commit.gpgsign false`.
  Before every push, `git log --format='%an %ae %cn %ce'` shows nothing else.
- Never switch on [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases):
  their files cannot be deleted.

## Before `windows = "store"`

Four places on the page speak of the Mac only. Each needs its Windows version first:

- "such as typing é": on Windows the key is the right Ctrl key, which types nothing by itself.
- A new version: "quit Dhvani and drag the new one over the old", and "macOS will stop it once more".
- It does not work: "Open Dhvani again".
- Removing it: all of its steps.

## With each version

1. `scripts/package-mac.sh`, then `scripts/site.py`. Read the page. It must not say Draft.
2. In the source repository: one commit for the version, holding what `package-mac.sh` cleaned (the contents of
   `Dhvani-<version>-source.zip`), and the tag `v<version>`.
3. A **draft** release for that tag with three files: `Dhvani-<version>.dmg`, `Dhvani-<version>-source.zip` and
   `SHA256SUMS.txt`. The source stands beside the program, as the licence asks.
4. Compare the SHA-256 that GitHub
   [computes itself](https://blog.github.com/changelog/2025-06-03-releases-now-expose-digests-for-release-assets/)
   for each file with `SHA256SUMS.txt`. Then publish the release.
5. Then the page: `target/site/index.html` and `card.png` into the page's repository.
6. `scripts/site.py live` fetches the page, its picture and every link, and compares them with what was built. It
   tries for up to 15 minutes, because GitHub Pages lets copies live for 10. It uses the internet, so it belongs to
   no level of `verify.sh`.

Links on the page name the version, not "latest", so that a page and its files always fit.

**Taking a version back:** revert the last commit of the page's repository, then delete the image from the release.
The source may stay. An old version is never removed without its source.
