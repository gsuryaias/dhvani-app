# Dhvani

Hold one key in any app, speak, and let go: your words are typed where the cursor is. English, Telugu and Hindi to
start with. The listening and the writing happen on your Mac. Nothing you say is sent anywhere.

**This is version 0.3.** Programs have tested it with recorded and computer-made speech. One person dictated with
versions 0.1 and 0.2 for a short time; nobody has yet with this one, whose key is new. [What changed](CHANGELOG.md). Windows is not ready.

- [Install](#install)
- [The first run](#the-first-run)
- [Using it](#using-it)
- [Languages, the key and your own words](#languages-the-key-and-your-own-words)
- [What it cannot do](#what-it-cannot-do)
- [When something is wrong](#when-something-is-wrong)
- [Removing it](#removing-it)
- [Source and licence](#source-and-licence)
- [Building it](#building-it)
- [Who made this](#who-made-this)

## Install

You need a Mac with an Apple chip (M1 or later) and macOS 13 or later, and an internet connection once.

1. Download `Dhvani-<version>.dmg` from the
   [releases page](https://github.com/gsuryaias/dhvani-app/releases/latest). Open it and **drag Dhvani onto
   Applications**. Open Dhvani from your Applications folder, not from the image. When you are done with the image, eject it (the eject button beside "Dhvani" in a Finder window).
   If you open Dhvani from anywhere else, the setup window may ask you to move it:

   <img src="assets/readme/1-move-it.png" width="480" alt="The setup window with a strip on top that asks you to quit Dhvani, drag it to Applications and open it there">

2. **If macOS says “Dhvani” Not Opened:** press **Done**, not Move to Trash. Open **System Settings**, **Privacy &
   Security**, scroll down, press **Open Anyway** (macOS offers it for about an hour) and type your login password.
   On macOS 13 and 14, Control-click Dhvani and choose **Open** instead. This happens because Dhvani is not registered
   with Apple's checking service. Only do it for a copy you got from someone you trust.

A setup window appears, and a small Dhvani picture appears at the top right of the screen, in the menu bar. From
that picture you reach everything, the [settings](#using-it) among it.

## The first run

The setup window goes one step at a time and says which step you are on. A step that is already done is passed
over. Nothing is allowed unless you click and then agree in macOS, and every step has a way to go on without it.
Until you press **Done** on the last page, the window opens again each time you start Dhvani yourself. When it
starts by itself as you log in, no window opens, and the picture in the menu bar shows that setup is waiting. After
**Done**, opening Dhvani shows its settings window. A button there opens the step for whatever needs you, and
closing that step brings you back.

### 3. Pick your languages

<img src="assets/readme/2-languages.png" width="480" alt="The first step: English, Telugu and Hindi, each ticked">

English, Telugu and Hindi are ticked. Press **Download**. It fetches about 110 MB of speech files, once. If the
connection drops, press **Try Again** and it carries on from where it was. As soon as one language is there you
can press **Start Now**.

### 4. Let it hear you

<img src="assets/readme/3-microphone.png" width="480" alt="The microphone step, showing the question macOS asks">

Press **Allow Microphone**, then choose **Allow** in macOS's question. If it was refused before, macOS does not
ask again: the window shows where to switch it on.

Then say your first words: hold the **right Option** key (marked ⌥, to the right of the space bar), speak, and let
go. Your words appear in the box in the window; keep that window in front while you speak. If nothing happens, or
your keyboard has no such key, press **Choose another key**.

### 5. Let it type for you

Until you allow it, Dhvani puts your words on the clipboard and you press **⌘V** to paste them. If you are happy
with that, press **I will press ⌘V**. To have it type for you, press **Open System Settings**. A small card stays
beside System Settings and shows each click. The red dot on it closes it.

<img src="assets/readme/4-card.png" width="240" alt="The card beside System Settings, with the four steps">

- The page is **Privacy & Security**, **System & App Protection Override** (macOS 27.3 or later). The card prints
  the way there, in case the page does not open by itself.
- Press **+** under the list and pick **Dhvani** (or press **ⓘ** beside it if it is there already), then
  **Choose Apps**, not the choice that overrides everything.
- Add each app you write in (your browser, mail, notes and so on) and change each from **Ask First** to
  **Always** (Apple's own help page writes **At Any Time**). Left on **Ask First**, nothing may be pasted.
  Then press **Done** on that sheet.
- On older macOS the page is called **Accessibility** (or **Device Control and Data Access**): turn on
  **Dhvani**.

In an app you did not add, you press ⌘V yourself. The card says **Pasted into …** once a dictation has really
arrived in an app.

If Dhvani could not yet read your clipboard, one more step offers **Keep My Copy**: your words pass through the
clipboard, and Dhvani puts back afterwards what you had copied before. If macOS asks, choose **Allow**. The same
choice is the box **Put back what I had copied** in the settings: if the words under it say that macOS does not let
Dhvani read the clipboard, click the box and set Dhvani to **Allow** on the page that opens.

<img src="assets/readme/5-ready.png" width="480" alt="The last page: You are ready">

On the last page you can tick **Open Dhvani when I log in**. Press **Done**.

### 6. Something missing? Open Dhvani again

Double-click Dhvani again. If setup was never finished, it opens at the first step that is left. After that it
shows the settings, which say what needs you.

<img src="assets/readme/6-microphone-off.png" width="480" alt="The setup window when the microphone is off: how to switch it on, with a button for the settings page">

macOS may later show what you allowed as entries under **Privacy & Security**, where you can switch them off
again.

## Using it

| You want to | Do this |
|---|---|
| Dictate | Hold the right Option key, speak, let go |
| Speak for longer without holding | Tap the right Option key twice quickly. Press it once to finish |
| Type a letter such as é | Use the left Option key |
| Throw away what you are saying | Press **Esc** while still speaking |
| Get the last text again | Menu, **Copy Last Text**, then ⌘V |
| Open the settings | Menu, **Settings…**; once setup is done, double-clicking Dhvani does the same |
| Quit | Menu, **Quit Dhvani**, or the same button in the settings |
| Change language while speaking | Pause for about a second, then carry on in the other language |

A small parrot near the bottom of the screen shows that Dhvani is listening, then writing. A tag beside it says when
something needs you, for example **Press ⌘ V to paste**, **No words heard** or **Microphone lost**.

The words go where your cursor is when they are ready. One dictation can be up to 5 minutes; the parrot warns you
30 seconds before. Locking the Mac or closing its lid ends a dictation, and your words are kept.

The **settings window** says at its left whether everything works, with what to do when something does not, and has
a box to try it in: with that window in front, what you say lands in the box. Every choice is on its right and
counts at once. It also opens when you start Dhvani yourself; a start at login stays out of the way. With one of
Dhvani's windows in front, ⌘, opens the settings, ⌘W closes the window and ⌘Q quits.

## Languages, the key and your own words

All of this is in the settings window. The menu under the Dhvani picture keeps **Language** too.

- **Listen for** (in the menu, **Language**). **Automatic** tells your languages apart. **Telugu Only** (and the
  others) writes everything in that one. Choose it if automatic keeps guessing wrong, which short sentences invite.
- **I speak** has a box for each language: ticked ones are in use. **Add…** downloads another of the languages the
  speech engine knows.
- **Follow a change of language at a pause** is ticked: pause between two languages and each is written in its
  own. Untick it if a sentence in one language comes out partly in another.
- **Microphone.** **Automatic** follows your Mac. Or pick one.
- **Key.** The right Option key, unless you choose another: Fn, or a combination such as ⌥⇧Space. None of them needs
  a permission. With Fn, macOS may open its own emoji list too. If you had ⌥⇧Space before version 0.3, Dhvani
  changes it to the right Option key once and tells you; choose ⌥⇧Space here to go back.
  **Other apps may listen for the same key**, and then both react. On one Mac, Claude opened a small window whenever the
  right Option key had been held, and Dhvani's paste went into that window. Muse can dictate with the same key, and
  ChatGPT can open when Option is tapped twice. macOS does not tell Dhvani about any of this. Choose another key, here
  or in the other app.
- **Leave out “um” and “uh” in English** is ticked. Untick it to keep them.
- **Dictionary**, **Edit…** opens a text file. Put names and special words in the `dictionary` line, such as
  `dictionary = ["Kalamkari", "Dhvani"]`. To always change one spelling into another, add a block like the
  example in the file. Save the file; it counts from your next dictation. If an entry can do nothing, the settings
  name it under **Dictionary**.
- **Open at login** starts Dhvani when you log in.

## What it cannot do

- **It makes mistakes.** In tests with people reading aloud and the language already chosen, about 9 words in 100 were
  wrong in English, 12 in Hindi and 22 in Telugu. Free speech, noise and accents will differ. **Automatic** can also
  take one language for another, mostly when you say only a few words.
- **One language at a time.** A change of language is followed when you pause between the two. English words
  inside a Telugu or Hindi sentence often come out in Telugu or Hindi letters, Telugu more than Hindi.
- **Very short speech** is the hardest: the language may be guessed wrong, or a short first sentence missed.
- **It types only into apps you chose** (on macOS 27.3 or later). Elsewhere you press ⌘V.
- **A copy you made may not come back** if it was very large, or many files. It also puts back a copied password,
  which can stop a password manager from clearing it. Untick **Put back what I had copied** in the settings if that
  matters.
- **Do not press ⌘V yourself just as your words arrive:** they can appear twice.
- **The right Option key still does its old work.** macOS tells Dhvani only that a key was typed, not which one, and
  only every half second. So when you use that key for something else:
  - the parrot and the microphone's orange dot show for up to a second, and nothing is written;
  - if you keep it down for longer than about a second, for example with the arrow keys, the parrot says
    **Cancelled**;
  - if you hold it for a second and a half before you type, Dhvani takes it that you are speaking: it records until you
    let go, and a stray word can follow;
  - now and then a very short hold is not noticed as typing, and **No words heard** or a stray word follows;
  - two letters typed quickly one after the other can start hands-free: the parrot stays, and one press ends it;
  - clicking or dragging with the key held records until you let go.
  For all of these the left Option key is free. In a password box the key may do nothing.
- **Long dictations use more memory** while Dhvani works on them.
- **An early version.** One person has used the one before it. **Not yet tried by a person:** the right Option key
  itself (programs have pressed it), an older macOS than 27.3, keyboards you plug in,
  Bluetooth headsets, noisy rooms, sleep and screen lock, password boxes.

## Privacy

Sound is kept in memory only while it is being turned into words, and never saved. The only thing Dhvani fetches
from the internet is its speech files. Its notes file (`~/Library/Logs/Dhvani/dhvani.log`) holds no words you
said. Your last ten texts are kept in memory, so that **Copy Last Text** has something to copy, and are gone when you
quit.

## When something is wrong

1. Click the Dhvani picture. The first line says what is going on.
2. Choose **Settings…**: its left side says what needs you, with a button for it.
   If you cannot find the picture, double-click Dhvani again: the settings open, or the setup window if you never
   finished it.
3. Quit Dhvani and open it again.
4. If you report it, the notes file is `~/Library/Logs/Dhvani/dhvani.log`. In Finder choose **Go**, **Go to
   Folder…**, and paste `~/Library/Logs/Dhvani`.

## Removing it

1. In the settings, untick **Open at login**, then press **Quit Dhvani**.
2. Drag **Dhvani** from Applications to the Trash.
3. In Finder choose **Go**, **Go to Folder…**, paste each of these and move what you find to the Trash:
   - `~/Library/Application Support/Dhvani` (the settings and the speech files, the large part)
   - `~/Library/Logs/Dhvani` (the notes file)
   - `~/Library/Preferences/dev.dhvani.app.plist` (only if it is there)
4. In **System Settings**, **Privacy & Security**, remove Dhvani with **−** on the page from step 5 above, and
   switch it off under **Microphone**, **Paste from Other Apps** and any other page where it is listed.

## Source and licence

Dhvani is free software under **GPL-3.0-or-later** ([LICENSE](LICENSE)), because its speech engine, Telegram's
[TinyASR](https://github.com/dkaraush/tinyasr), is. Whose work is inside is listed in
[THIRD-PARTY.md](THIRD-PARTY.md), and **Licences…** in the settings opens the same list.

`scripts/package-mac.sh` makes the download and, beside it, `Dhvani-<version>-source.zip`: the source that builds it,
libraries included. If you give the app to anyone, give them both.

Dhvani is not made by, or connected with, Apple, Microsoft or Telegram.

## Building it

With Rust 1.101.0 (the version `rust-toolchain.toml` names) and Apple's command line tools,
`scripts/bundle-mac.sh dhvani` builds `target/Dhvani.app`. macOS before 15 also needs `jq`, which later versions
bring. The libraries are in `third-party/`, for the Mac and for Windows, so none has to be fetched. To build for
another system or to change a library, take the four lines for `third-party` out of `.cargo/config.toml`; cargo then
fetches them.

`COMMIT.txt` names the commit this source was made from. It is a commit of the project's own repository,
which you cannot look up from here.
## Who made this

I am GSS Praveenchand, an IAS officer in Andhra Pradesh. The engineer in me was remembering old college days at IIT Patna,
so I made Dhvani out of curiosity. It is a personal hobby project, so expect some mistakes.

<a href="https://www.linkedin.com/in/praveenchandgss/"><img src="site/icons/linkedin.png" width="36" alt="LinkedIn"></a>
<a href="https://x.com/gSuryaIAS"><img src="site/icons/x.png" width="36" alt="X"></a>
<a href="https://www.instagram.com/praveenchandias/"><img src="site/icons/instagram.png" width="36" alt="Instagram"></a>
