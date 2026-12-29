//! `record-set`: the user reads the test sentences, one by one. Each recording is saved as `<id>.wav` with its
//! sentence in `<id>.txt`, in the cache folder, outside the repository. Session 5 measures with them.

use std::io::{self, BufRead};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use dhvani_audio::CaptureMic;
use dhvani_core::{Event, Mic, SessionId};

use super::check::{choice, describe};
use super::files::write_wav;
use super::sentences::{self, Sentence};
use super::{confirm, loudness, queue, shown, wait_heard, wait_live};
use crate::common::{Failure, say};

/// Quieter than this and the recording is worth a second look. It is kept if the user says so.
const QUIET_PEAK_DB: f64 = -40.0;
/// This close to full scale the loud parts are cut off.
const CLIPPED_PEAK_DB: f64 = -0.1;

pub(super) fn record_set(
    folder: &Path,
    list: bool,
    again: bool,
    only: &[String],
    device: Option<String>,
) -> Result<(), Failure> {
    let sentences = chosen(only)?;
    if list {
        for s in &sentences {
            say(format!("{:<8} {:<20} {}", s.id, s.language(), s.text))?;
        }
        return Ok(());
    }
    let todo: Vec<Sentence> = sentences
        .iter()
        .filter(|s| again || !recorded(folder, s))
        .copied()
        .collect();
    let done = sentences.len() - todo.len();
    if todo.is_empty() {
        return say(format!(
            "All {done} are recorded in {}. Use --again to redo them.",
            shown(folder)
        ));
    }
    let choice = choice(device);
    let name = describe(&choice)?;
    confirm(&format!(
        "This records your voice reading {} sentences with: {name}.\n\
         The recordings stay on this Mac, in {}. {done} are there already.",
        todo.len(),
        shown(folder)
    ))?;
    std::fs::create_dir_all(folder)?;

    let (sender, events) = queue();
    let mut mic = CaptureMic::real(sender);
    mic.choose(&choice);
    let mut user = User {
        input: &mut io::stdin().lock(),
        tell: &mut |line: &str| say(line),
    };
    read_aloud(&mut mic, &events, &mut user, folder, &todo)
}

/// The sentences with the ids in `only`, or all of them.
fn chosen(only: &[String]) -> Result<Vec<Sentence>, Failure> {
    let all = sentences::all();
    if let Some(unknown) = only.iter().find(|id| !all.iter().any(|s| s.id == **id)) {
        return Err(Failure::Usage(format!(
            "there is no sentence {unknown}; see --list"
        )));
    }
    Ok(all
        .into_iter()
        .filter(|s| only.is_empty() || only.iter().any(|id| id == s.id))
        .collect())
}

fn recorded(folder: &Path, sentence: &Sentence) -> bool {
    ["wav", "txt"]
        .iter()
        .all(|ext| folder.join(format!("{}.{ext}", sentence.id)).is_file())
}

fn save(folder: &Path, sentence: &Sentence, audio: &[f32]) -> Result<(), Failure> {
    write_wav(&folder.join(format!("{}.wav", sentence.id)), audio)?;
    let part = folder.join(format!("{}.part", sentence.id));
    std::fs::write(&part, format!("{}\n", sentence.text))?;
    std::fs::rename(part, folder.join(format!("{}.txt", sentence.id)))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// Just Enter.
    Go,
    Again,
    Skip,
    Stop,
}

/// The person at the terminal: what they type and what they are shown.
struct User<'a> {
    input: &'a mut dyn BufRead,
    tell: &'a mut dyn FnMut(&str) -> Result<(), Failure>,
}

impl User<'_> {
    /// Asks until the answer is one of Enter, r, s or q. The end of the input stops.
    fn ask(&mut self, question: &str) -> Result<Answer, Failure> {
        loop {
            (self.tell)(question)?;
            let mut line = String::new();
            if self.input.read_line(&mut line)? == 0 {
                return Ok(Answer::Stop);
            }
            match line.trim() {
                "" => return Ok(Answer::Go),
                "r" => return Ok(Answer::Again),
                "s" => return Ok(Answer::Skip),
                "q" => return Ok(Answer::Stop),
                _ => {}
            }
        }
    }
}

/// One take: opens, waits until the user says they have finished, and closes.
fn take(
    mic: &mut dyn Mic,
    events: &Receiver<Event>,
    user: &mut User,
    id: SessionId,
) -> Result<Arc<[f32]>, Failure> {
    mic.start(id);
    let heard = (|| {
        wait_live(events, id)?;
        (user.tell)("  Recording. Read it now, then press Enter.")?;
        user.input.read_line(&mut String::new())?;
        mic.stop(id);
        wait_heard(events, id)
    })();
    if heard.is_err() {
        // A wait that gave up leaves the microphone open otherwise. An ended id ignores this.
        mic.cancel(id);
    }
    heard
}

/// The dialogue, with the microphone and the keyboard passed in.
fn read_aloud(
    mic: &mut dyn Mic,
    events: &Receiver<Event>,
    user: &mut User,
    folder: &Path,
    todo: &[Sentence],
) -> Result<(), Failure> {
    let mut takes: SessionId = 0;
    let mut kept = 0;
    'sentences: for (number, sentence) in todo.iter().enumerate() {
        loop {
            (user.tell)(&format!(
                "\n[{}/{}] {}  {}\n\n    {}\n",
                number + 1,
                todo.len(),
                sentence.id,
                sentence.language(),
                sentence.text
            ))?;
            match user.ask("Enter: record   s: skip   q: stop")? {
                Answer::Go | Answer::Again => {}
                Answer::Skip => continue 'sentences,
                Answer::Stop => break 'sentences,
            }
            takes += 1;
            let audio = match take(mic, events, user, takes) {
                Ok(audio) => Some(audio),
                // Without permission or a device, another try cannot help.
                Err(failure @ Failure::Blocked(_)) => return Err(failure),
                Err(failure) => {
                    (user.tell)(&format!("  That did not work: {failure}"))?;
                    None
                }
            };
            let question = match &audio {
                Some(audio) => {
                    let (peak, _) = loudness(audio);
                    (user.tell)(&format!(
                        "  {:.1} s, peak {peak:.0} dBFS",
                        audio.len() as f64 / 16_000.0
                    ))?;
                    if peak < QUIET_PEAK_DB {
                        (user.tell)(
                            "  That is very quiet. Check the microphone, or record it again.",
                        )?;
                    } else if peak > CLIPPED_PEAK_DB {
                        (user.tell)(
                            "  That is so loud that it distorts. A little further away is better.",
                        )?;
                    }
                    "Enter: keep it   r: record again   s: skip   q: stop without keeping it"
                }
                None => "Enter or r: try again   s: skip   q: stop",
            };
            match (user.ask(question)?, audio) {
                (Answer::Go, Some(audio)) => {
                    save(folder, sentence, &audio)?;
                    kept += 1;
                    continue 'sentences;
                }
                (Answer::Go | Answer::Again, _) => {}
                (Answer::Skip, _) => continue 'sentences,
                (Answer::Stop, _) => break 'sentences,
            }
        }
    }
    (user.tell)(&format!(
        "\n{kept} kept, {} not. They are in {}. Run it again to do the rest.",
        todo.len() - kept,
        shown(folder)
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use dhvani_audio::Pace;
    use dhvani_core::{EventSender, MicChoice, MicError};

    use super::*;

    /// A second of a tone, as loud as said, for the stand-in microphone.
    fn source(folder: &Path, loudest: f32) -> PathBuf {
        let path = folder.join("source.wav");
        let tone: Vec<f32> = (0..16_000)
            .map(|n| loudest * (n as f32 * 0.39).sin())
            .collect();
        write_wav(&path, &tone).expect("written");
        path
    }

    /// Runs the dialogue over the first three sentences with these lines typed. Gives the ids that were saved and
    /// everything that was shown.
    fn run_with(lines: &str, loudest: f32) -> (Vec<&'static str>, String) {
        let temp = tempfile::tempdir().expect("temp folder");
        let out = temp.path().join("recordings");
        std::fs::create_dir(&out).expect("folder");
        let (sender, events) = queue();
        let files = [source(temp.path(), loudest)];
        let mut mic = CaptureMic::wav(sender, &files, Pace::Fast).expect("loaded");
        let todo = &sentences::all()[..3];
        let mut shown = String::new();
        let mut user = User {
            input: &mut lines.as_bytes(),
            tell: &mut |line: &str| {
                shown.push_str(line);
                shown.push('\n');
                Ok(())
            },
        };
        read_aloud(&mut mic, &events, &mut user, &out, todo).expect("ran");
        let saved = todo
            .iter()
            .filter(|s| {
                if !recorded(&out, s) {
                    return false;
                }
                let text = std::fs::read_to_string(out.join(format!("{}.txt", s.id)));
                assert_eq!(text.expect("text"), format!("{}\n", s.text));
                let audio =
                    dhvani_audio::WavClip::read(&out.join(format!("{}.wav", s.id))).expect("audio");
                assert_eq!((audio.format.rate, audio.format.channels), (16_000, 1));
                assert_eq!(audio.samples.len(), 16_000);
                true
            })
            .map(|s| s.id)
            .collect();
        (saved, shown)
    }

    /// The ids saved after these lines, with an ordinary voice.
    fn typed(lines: &str) -> Vec<&'static str> {
        run_with(lines, 0.3).0
    }

    #[test]
    fn a_very_quiet_or_distorted_take_is_pointed_out_and_still_kept() {
        for (loudest, warning) in [(0.002, "very quiet"), (1.0, "distorts")] {
            let (saved, shown) = run_with("\n\n\nq\n", loudest);
            assert_eq!(saved, ["en-1"]);
            assert!(shown.contains(warning), "{shown}");
        }
        let (_, shown) = run_with("\n\n\nq\n", 0.3);
        assert!(!shown.contains("quiet") && !shown.contains("distorts"));
    }

    #[test]
    fn keep_repeat_skip_and_stop() {
        // Each take is: Enter to record, Enter when finished, then what to do with it.
        let keep = "\n\n\n";
        assert_eq!(typed(&keep.repeat(3)), ["en-1", "en-2", "en-3"]);
        // Skip the first before recording, record the second twice, stop at the third.
        assert_eq!(typed("s\n\n\nr\n\n\n\nq\n"), ["en-2"]);
        // Skip after a take keeps nothing of it; stop after a take keeps nothing of it either.
        assert_eq!(typed("\n\ns\n\n\nq\n"), Vec::<&str>::new());
        // Unknown answers are asked again, and the end of the input stops.
        assert_eq!(typed("x\n\n\nwhat\n\n"), ["en-1"]);
        assert_eq!(typed(""), Vec::<&str>::new());
    }

    /// A microphone that fails at once, and remembers what it was told to forget.
    struct Fails(EventSender, Vec<SessionId>);

    impl Mic for Fails {
        fn choose(&mut self, _: &MicChoice) {}
        fn start(&mut self, id: SessionId) {
            (self.0)(Event::MicLost(id, MicError::Disconnected, None));
        }
        fn stop(&mut self, _: SessionId) {}
        fn cancel(&mut self, id: SessionId) {
            self.1.push(id);
        }
    }

    #[test]
    fn a_take_that_fails_closes_the_microphone_and_keeps_nothing() {
        let temp = tempfile::tempdir().expect("temp folder");
        let (sender, events) = queue();
        let mut mic = Fails(sender, Vec::new());
        // Record, then stop at the question that follows the failure.
        let mut user = User {
            input: &mut "\nq\n".as_bytes(),
            tell: &mut |_: &str| Ok(()),
        };
        let todo = &sentences::all()[..1];
        read_aloud(&mut mic, &events, &mut user, temp.path(), todo).expect("ran");
        assert_eq!(mic.1, [1]);
        assert!(!recorded(temp.path(), &todo[0]));
    }

    #[test]
    fn sentences_can_be_chosen_by_id() {
        let ids = |only: &[&str]| {
            let only: Vec<String> = only.iter().map(|&s| s.into()).collect();
            chosen(&only).map(|list| list.iter().map(|s| s.id).collect::<Vec<_>>())
        };
        assert_eq!(ids(&[]).expect("all").len(), 24);
        assert_eq!(ids(&["hi-en-2", "te-1"]).expect("two"), ["te-1", "hi-en-2"]);
        assert_eq!(ids(&["te-9"]).map_err(|f| f.code()).err(), Some(2));
    }
}
