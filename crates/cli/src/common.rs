//! What every command shares: where the models are, how to fail, and reading a WAV file.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use dhvani_asr::Engine;
use dhvani_core::{AsrError, Lang, Utterance};

/// How a command ends when it does not succeed.
#[derive(Debug)]
pub enum Failure {
    /// Code 1: it ran and the result is wrong, or it broke.
    Failed(String),
    /// Code 2: asked for something that makes no sense.
    Usage(String),
    /// Code 77: it could not run, because something needed is missing.
    Blocked(String),
}

impl Failure {
    pub fn code(&self) -> u8 {
        match self {
            Failure::Failed(_) => 1,
            Failure::Usage(_) => 2,
            Failure::Blocked(_) => 77,
        }
    }
}

/// One line on stderr.
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (prefix, message) = match self {
            Failure::Failed(message) => ("error", message),
            Failure::Usage(message) => ("usage", message),
            Failure::Blocked(message) => ("blocked", message),
        };
        write!(f, "{prefix}: {}", message.replace('\n', " "))
    }
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Failure {
        Failure::Failed(format!("{error:#}"))
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Failure {
        Failure::Failed(error.to_string())
    }
}

impl From<AsrError> for Failure {
    fn from(error: AsrError) -> Failure {
        match error {
            AsrError::ModelMissing { file } => Failure::Blocked(format!(
                "models missing: {file} (run: dhvani-cli models fetch)"
            )),
            other => Failure::Failed(other.to_string()),
        }
    }
}

/// Prints a line of the result on stdout. Every command uses this, not `println!`, which panics (code 101) when
/// the reader has gone, as with `| head`.
pub fn say(line: impl fmt::Display) -> Result<(), Failure> {
    put(&mut io::stdout().lock(), line)
}

/// Prints a line about what is going on, on stderr.
pub fn note(line: impl fmt::Display) {
    // There is nowhere left to report a failure to.
    let _ = put(&mut io::stderr().lock(), line);
}

/// A reader that has gone is not a failure: the command finishes its work and exits as it would have.
fn put(to: &mut dyn Write, line: impl fmt::Display) -> Result<(), Failure> {
    match writeln!(to, "{line}") {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}

/// What the options before the command and the surroundings say.
pub struct Globals {
    /// The model folder. It may not exist yet.
    pub models: PathBuf,
    /// Where builds, models and test sets are kept on this machine (`DHVANI_CACHE`).
    pub cache: PathBuf,
}

impl Globals {
    pub fn load(models: Option<PathBuf>) -> Result<Globals, Failure> {
        let home = directories::BaseDirs::new()
            .map(|dirs| dirs.home_dir().to_owned())
            .ok_or_else(|| Failure::Blocked("there is no home folder".into()))?;
        let file = match local_env() {
            Some(path) => parse_env(&std::fs::read_to_string(path)?, &home),
            None => HashMap::new(),
        };
        let env = |name: &str| std::env::var(name).ok();
        Ok(resolve(models, &env, &file, &home))
    }
}

/// A variable that is set wins over `local.env`; an empty one counts as not set.
fn resolve(
    flag: Option<PathBuf>,
    env: &dyn Fn(&str) -> Option<String>,
    file: &HashMap<String, String>,
    home: &Path,
) -> Globals {
    let get = |name: &str| {
        env(name)
            .filter(|value| !value.is_empty())
            .or_else(|| file.get(name).filter(|value| !value.is_empty()).cloned())
    };
    let cache = get("DHVANI_CACHE").map_or_else(|| home.join(".dhvani-dev"), PathBuf::from);
    let models = flag
        .or_else(|| get("DHVANI_MODELS").map(PathBuf::from))
        .unwrap_or_else(|| cache.join("models"));
    Globals { models, cache }
}

/// `local.env` at the top of the checkout: looked for upwards from here, then from the program.
fn local_env() -> Option<PathBuf> {
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    for start in starts.into_iter().flatten() {
        if let Some(top) = start.ancestors().find(|dir| dir.join(".git").exists()) {
            let file = top.join("local.env");
            return file.is_file().then_some(file);
        }
    }
    None
}

/// `NAME=value` lines as the shell scripts write them: `export` and quotes are allowed, `$HOME` is expanded.
fn parse_env(text: &str, home: &Path) -> HashMap<String, String> {
    let home = home.to_string_lossy();
    let mut values = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        if line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let quoted = |quote: char| value.strip_prefix(quote)?.split_once(quote).map(|(v, _)| v);
        let value = match (quoted('"'), quoted('\'')) {
            (Some(inside), _) => inside.replace("${HOME}", &home).replace("$HOME", &home),
            // Nothing is expanded inside single quotes.
            (None, Some(inside)) => inside.to_owned(),
            (None, None) => value
                .split(" #")
                .next()
                .unwrap_or(value)
                .trim_end()
                .replace("${HOME}", &home)
                .replace("$HOME", &home),
        };
        values.insert(name.trim().to_owned(), value);
    }
    values
}

/// A WAV file as the engine wants it. It must be 16 kHz; channels are averaged.
pub fn read_wav(path: &Path) -> Result<Vec<f32>, Failure> {
    let failed = |what: String| Failure::Failed(format!("{}: {what}", path.display()));
    let mut reader = hound::WavReader::open(path).map_err(|e| failed(e.to_string()))?;
    let spec = reader.spec();
    if spec.sample_rate != Utterance::SAMPLE_RATE {
        return Err(failed(format!(
            "it is {} Hz, and 16000 Hz is needed",
            spec.sample_rate
        )));
    }
    let samples: Result<Vec<f32>, hound::Error> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect(),
        hound::SampleFormat::Int => {
            let full = (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|s| s as f32 / full))
                .collect()
        }
    };
    let samples = samples.map_err(|e| failed(e.to_string()))?;
    let channels = usize::from(spec.channels.max(1));
    Ok(samples
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect())
}

/// The engine with `languages` loaded from the model folder.
pub fn engine(
    globals: &Globals,
    languages: &[Lang],
    threads: Option<usize>,
) -> Result<Engine, Failure> {
    Ok(match threads {
        Some(threads) => Engine::open_with_threads(&globals.models, languages, threads)?,
        None => Engine::open(&globals.models, languages)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> HashMap<String, String> {
        parse_env(text, Path::new("/home/x"))
    }

    #[test]
    fn local_env_is_read_like_a_shell_would() {
        let values = file(
            "# comment\nDHVANI_CACHE=\"$HOME/.dhvani-dev\"\nexport A=${HOME}/a # note\nB='$HOME'\n\nnonsense\n",
        );
        assert_eq!(values["DHVANI_CACHE"], "/home/x/.dhvani-dev");
        assert_eq!(values["A"], "/home/x/a");
        assert_eq!(values["B"], "$HOME");
        assert_eq!(values.len(), 3);
    }

    #[test]
    fn the_model_folder_is_found_in_order() {
        let none = |_: &str| None;
        let home = Path::new("/home/x");
        let models = |flag: Option<&str>, env: &dyn Fn(&str) -> Option<String>, text: &str| {
            resolve(flag.map(PathBuf::from), env, &file(text), home).models
        };
        let both = "DHVANI_MODELS=/m\nDHVANI_CACHE=/c";
        assert_eq!(models(Some("/flag"), &none, both), Path::new("/flag"));
        assert_eq!(models(None, &none, both), Path::new("/m"));
        assert_eq!(
            models(None, &none, "DHVANI_CACHE=/c"),
            Path::new("/c/models")
        );
        assert_eq!(
            models(None, &none, ""),
            Path::new("/home/x/.dhvani-dev/models")
        );
        // What is set wins over the file; set to nothing does not.
        let set = |name: &str| (name == "DHVANI_CACHE").then(|| "/env".to_owned());
        assert_eq!(
            models(None, &set, "DHVANI_CACHE=/c"),
            Path::new("/env/models")
        );
        let empty = |_: &str| Some(String::new());
        assert_eq!(
            models(None, &empty, "DHVANI_CACHE=/c"),
            Path::new("/c/models")
        );
    }

    #[test]
    fn wav_files_are_read_to_mono_floats() {
        let folder = tempfile::tempdir().expect("temp folder");
        let path = folder.path().join("a.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("created");
        for sample in [16_384i16, 0, -32_768, -32_768] {
            writer.write_sample(sample).expect("written");
        }
        writer.finalize().expect("closed");
        assert_eq!(read_wav(&path).expect("read"), [0.25, -1.0]);

        let spec = hound::WavSpec {
            sample_rate: 8_000,
            ..spec
        };
        hound::WavWriter::create(&path, spec)
            .and_then(hound::WavWriter::finalize)
            .expect("written");
        assert_eq!(read_wav(&path).map_err(|f| f.code()).err(), Some(1));
    }

    #[test]
    fn a_closed_pipe_is_not_a_failure() {
        struct Broken(io::ErrorKind);
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        assert!(put(&mut Broken(io::ErrorKind::BrokenPipe), "x").is_ok());
        let full = put(&mut Broken(io::ErrorKind::StorageFull), "x");
        assert_eq!(full.map_err(|f| f.code()).err(), Some(1));
    }

    #[test]
    fn failures_map_to_the_exit_codes() {
        let missing = Failure::from(AsrError::ModelMissing {
            file: "en.tzf".into(),
        });
        assert_eq!(missing.code(), 77);
        assert!(
            missing
                .to_string()
                .starts_with("blocked: models missing: en.tzf")
        );
        let broken = Failure::from(AsrError::Engine("x\ny".into()));
        assert_eq!(broken.code(), 1);
        assert!(!broken.to_string().contains('\n'));
        assert_eq!(Failure::Usage(String::new()).code(), 2);
    }
}
