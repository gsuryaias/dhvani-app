//! The "rough sound form": is a word written in Telugu or Devanagari the same spoken word as
//! one written in English letters?
//!
//! Both are turned into consonant classes and vowel nuclei. Consonants decide. Vowels are only
//! asked when there are fewer than three consonants, because short words collide too easily
//! (`bill` and బాల, "a girl", are both `bl`).
//!
//! It is a diagnostic aid ("did the engine hear it?") and the matcher of the M2 experiment.
//! English spelling is not sound, so there is a small table of exceptions; callers can ask how
//! many words needed it.

// Vowel classes, as bits, because English letters leave more than one open.
pub const A: u16 = 1;
pub const E: u16 = 2;
pub const I: u16 = 4;
pub const O: u16 = 8;
pub const U: u16 = 16;
pub const AI: u16 = 32;
pub const AU: u16 = 64;
pub const OI: u16 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// A consonant class: k g c j t d n p b m y r l v s S h f.
    C(char),
    /// A vowel nucleus and the classes it may be.
    V(u16),
}

/// The reduced form that is compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// Consonant classes in order, with '@' first when the word starts with a vowel.
    pub skeleton: String,
    pub vowels: Vec<u16>,
    pub ends_in_vowel: bool,
}

impl Sound {
    pub fn consonants(&self) -> usize {
        self.skeleton.chars().filter(|&c| c != '@').count()
    }
}

fn reduce(units: &[Unit]) -> Sound {
    // "kampyūṭar" and "computer": a glide after a consonant is not kept.
    let mut v: Vec<Unit> = Vec::with_capacity(units.len());
    for &u in units {
        if u == Unit::C('y') && matches!(v.last(), Some(Unit::C(_))) {
            continue;
        }
        // Two vowels with nothing between are one nucleus: a diphthong.
        if let (Unit::V(a), Some(Unit::V(b))) = (u, v.last_mut()) {
            *b |= a;
            continue;
        }
        // Doubled consonants are one, when nothing stands between them.
        if let (Unit::C(c), Some(Unit::C(d))) = (u, v.last())
            && c == *d
        {
            continue;
        }
        v.push(u);
    }
    let mut skeleton = String::new();
    if matches!(v.first(), Some(Unit::V(_))) {
        skeleton.push('@');
    }
    let mut vowels = Vec::new();
    for u in &v {
        match *u {
            Unit::C(c) => skeleton.push(c),
            Unit::V(set) => vowels.push(set),
        }
    }
    Sound {
        skeleton,
        vowels,
        ends_in_vowel: matches!(v.last(), Some(Unit::V(_))),
    }
}

/// Does the native word `n` sound like the English word `e`?
pub fn matches(n: &Sound, e: &Sound) -> bool {
    if n.skeleton != e.skeleton || n.skeleton.is_empty() {
        return false;
    }
    if n.consonants() >= 3 {
        return true;
    }
    vowels_close(n, e)
}

pub fn vowels_close(n: &Sound, e: &Sound) -> bool {
    let mut nv = n.vowels.clone();
    // Telugu adds a final u to English words: బస్సు "bus", కారు "car".
    if n.ends_in_vowel && !e.ends_in_vowel && nv.last() == Some(&U) && nv.len() > e.vowels.len() {
        nv.pop();
    } else if n.ends_in_vowel != e.ends_in_vowel {
        return false;
    }
    nv.len() == e.vowels.len() && nv.iter().zip(&e.vowels).all(|(a, b)| a & b != 0)
}

/// How many of the nuclei agree, to rank candidates with the same consonants.
pub fn vowel_score(n: &Sound, e: &Sound) -> f32 {
    let len = n.vowels.len().max(e.vowels.len());
    if len == 0 {
        return 1.0;
    }
    let same = n
        .vowels
        .iter()
        .zip(&e.vowels)
        .filter(|(a, b)| **a & **b != 0)
        .count();
    let penalty = if n.ends_in_vowel != e.ends_in_vowel {
        0.5
    } else {
        0.0
    };
    (same as f32 - penalty).max(0.0) / len as f32
}

// ---------------------------------------------------------------------------------------------
// Telugu and Devanagari, by fixed tables.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Telugu,
    Devanagari,
}

enum Sign {
    Consonant(char),
    Vowel(u16),
    /// A vowel sign, replacing the consonant's own "a".
    Matra(u16),
    /// ృ, ऋ: a consonant and a vowel.
    Vocalic(u16, bool),
    Virama,
    Nasal,
    Visarga,
    Nukta,
    Other,
}

fn telugu(c: char) -> Sign {
    use Sign::*;
    match c {
        'అ' | 'ఆ' => Vowel(A),
        'ఇ' | 'ఈ' => Vowel(I),
        'ఉ' | 'ఊ' => Vowel(U),
        'ఋ' => Vocalic(U, false),
        'ఎ' | 'ఏ' => Vowel(E),
        'ఐ' => Vowel(AI),
        'ఒ' | 'ఓ' => Vowel(O),
        'ఔ' => Vowel(AU),
        'ా' => Matra(A),
        'ి' | 'ీ' => Matra(I),
        'ు' | 'ూ' => Matra(U),
        'ృ' | 'ౄ' => Vocalic(U, true),
        'ె' | 'ే' => Matra(E),
        'ై' => Matra(AI),
        'ొ' | 'ో' => Matra(O),
        'ౌ' => Matra(AU),
        '్' => Virama,
        'ం' | 'ఁ' | 'ఀ' => Nasal,
        'ః' => Visarga,
        'క' | 'ఖ' => Consonant('k'),
        'గ' | 'ఘ' => Consonant('g'),
        'ఙ' | 'ఞ' | 'ణ' | 'న' => Consonant('n'),
        'చ' | 'ఛ' | 'ౘ' => Consonant('c'),
        'జ' | 'ఝ' | 'ౙ' => Consonant('j'),
        'ట' | 'ఠ' | 'త' | 'థ' => Consonant('t'),
        'డ' | 'ఢ' | 'ద' | 'ధ' => Consonant('d'),
        'ప' => Consonant('p'),
        'ఫ' => Consonant('f'),
        'బ' | 'భ' => Consonant('b'),
        'మ' => Consonant('m'),
        'య' => Consonant('y'),
        'ర' | 'ఱ' => Consonant('r'),
        'ల' | 'ళ' | 'ఴ' => Consonant('l'),
        'వ' => Consonant('v'),
        'శ' | 'ష' => Consonant('S'),
        'స' => Consonant('s'),
        'హ' => Consonant('h'),
        _ => Other,
    }
}

fn devanagari(c: char) -> Sign {
    use Sign::*;
    match c {
        'अ' | 'आ' => Vowel(A),
        'इ' | 'ई' => Vowel(I),
        'उ' | 'ऊ' => Vowel(U),
        'ऋ' => Vocalic(I, false),
        'ऍ' => Vowel(E | A),
        'ऎ' | 'ए' => Vowel(E),
        'ऐ' => Vowel(AI | E),
        'ऑ' => Vowel(O | A),
        'ऒ' | 'ओ' => Vowel(O),
        'औ' => Vowel(AU | O),
        'ा' => Matra(A),
        'ि' | 'ी' => Matra(I),
        'ु' | 'ू' => Matra(U),
        'ृ' | 'ॄ' => Vocalic(I, true),
        'ॅ' => Matra(E | A),
        'ॆ' | 'े' => Matra(E),
        'ै' => Matra(AI | E),
        'ॉ' => Matra(O | A),
        'ॊ' | 'ो' => Matra(O),
        'ौ' => Matra(AU | O),
        '्' => Virama,
        'ं' | 'ँ' => Nasal,
        'ः' => Visarga,
        '\u{093C}' => Nukta,
        'क' | 'ख' => Consonant('k'),
        'ग' | 'घ' => Consonant('g'),
        'ङ' | 'ञ' | 'ण' | 'न' | 'ऩ' => Consonant('n'),
        'च' | 'छ' => Consonant('c'),
        'ज' | 'झ' => Consonant('j'),
        'ट' | 'ठ' | 'त' | 'थ' => Consonant('t'),
        'ड' | 'ढ' | 'द' | 'ध' => Consonant('d'),
        'प' => Consonant('p'),
        'फ' => Consonant('f'),
        'ब' | 'भ' => Consonant('b'),
        'म' => Consonant('m'),
        'य' => Consonant('y'),
        'र' | 'ऱ' => Consonant('r'),
        'ल' | 'ळ' | 'ऴ' => Consonant('l'),
        'व' => Consonant('v'),
        'श' | 'ष' => Consonant('S'),
        'स' => Consonant('s'),
        'ह' => Consonant('h'),
        _ => Other,
    }
}

/// The possible sounds of a word in Telugu or Devanagari letters; empty if it is in neither.
pub fn native(word: &str) -> Vec<Sound> {
    let script = if word.chars().any(|c| ('\u{0C00}'..='\u{0C7F}').contains(&c)) {
        Script::Telugu
    } else if word.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c)) {
        Script::Devanagari
    } else {
        return Vec::new();
    };
    let chars: Vec<char> = word
        .chars()
        .filter(|&c| c != '\u{200C}' && c != '\u{200D}')
        .collect();
    let mut units: Vec<Unit> = Vec::new();
    // Where ज or జ stands, which also writes English "z" (జీరో, zero).
    let mut maybe_z: Vec<usize> = Vec::new();
    let mut inherent = false; // the last consonant still has its own "a"
    let mut nasal: Vec<usize> = Vec::new(); // positions decided once we see what follows
    for &c in &chars {
        let sign = if script == Script::Telugu {
            telugu(c)
        } else {
            devanagari(c)
        };
        let flush = |units: &mut Vec<Unit>, inherent: &mut bool| {
            if *inherent {
                units.push(Unit::V(A));
                *inherent = false;
            }
        };
        match sign {
            Sign::Consonant(k) => {
                flush(&mut units, &mut inherent);
                if k == 'j' && (c == 'ज' || c == 'జ') {
                    maybe_z.push(units.len());
                }
                units.push(Unit::C(k));
                inherent = true;
            }
            Sign::Matra(v) => {
                units.push(Unit::V(v));
                inherent = false;
            }
            Sign::Vowel(v) => {
                flush(&mut units, &mut inherent);
                units.push(Unit::V(v));
            }
            Sign::Vocalic(v, matra) => {
                if !matra {
                    flush(&mut units, &mut inherent);
                }
                units.push(Unit::C('r'));
                units.push(Unit::V(v));
                inherent = false;
            }
            Sign::Virama => inherent = false,
            Sign::Nasal => {
                flush(&mut units, &mut inherent);
                nasal.push(units.len());
                units.push(Unit::C('n'));
            }
            Sign::Visarga => {
                flush(&mut units, &mut inherent);
                units.push(Unit::C('h'));
            }
            Sign::Nukta => {
                if let Some(Unit::C(k)) = units.last_mut() {
                    *k = match *k {
                        'j' => 's',
                        'd' => 'r',
                        other => other,
                    };
                    maybe_z.retain(|&p| p + 1 != units.len());
                }
            }
            Sign::Other => {}
        }
    }
    // Hindi drops the final "a" (schwa); Telugu says it.
    if inherent && script == Script::Telugu {
        units.push(Unit::V(A));
    }
    for &at in &nasal {
        let labial = matches!(units.get(at + 1), Some(Unit::C('p' | 'f' | 'b' | 'm')));
        // A final ం is said "m" in Telugu (ప్రోగ్రాం, program); a final ं is "n" in Hindi.
        let final_telugu = script == Script::Telugu && at + 1 == units.len();
        if labial || final_telugu {
            units[at] = Unit::C('m');
        }
    }
    let mut readings = vec![units.clone()];
    if !maybe_z.is_empty() {
        for &at in &maybe_z {
            units[at] = Unit::C('s');
        }
        readings.push(units);
    }
    // Two spellings habits that add a య or य which English does not have.
    for r in readings.clone() {
        // Between two vowels: హెయిర్ "hair", डायनोसॉर "dinosaur".
        let mut glided: Vec<Unit> = Vec::with_capacity(r.len());
        for (i, &u) in r.iter().enumerate() {
            let between =
                i > 0 && matches!(r[i - 1], Unit::V(_)) && matches!(r.get(i + 1), Some(Unit::V(_)));
            if !(u == Unit::C('y') && between) {
                glided.push(u);
            }
        }
        // Before an English "a" at the start: యాక్సెస్ "access", యాప్ "app".
        if glided.len() > 1 && glided[0] == Unit::C('y') && glided[1] == Unit::V(A) {
            readings.push(glided[1..].to_vec());
        }
        readings.push(glided);
    }
    let mut out: Vec<Sound> = Vec::new();
    for r in readings {
        let sound = reduce(&r);
        if !out.contains(&sound) {
            out.push(sound);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// English spelling, by rules and a few exceptions.

/// Words whose spelling would mislead the rules, respelled.
const EXCEPTIONS: &[(&str, &[&str])] = &[
    ("one", &["van"]),
    ("once", &["vans"]),
    ("two", &["tu"]),
    ("to", &["tu"]),
    ("do", &["du"]),
    ("who", &["hu"]),
    ("whose", &["hus"]),
    ("whole", &["hol"]),
    ("you", &["yu"]),
    ("your", &["yor"]),
    ("hour", &["avar"]),
    ("hours", &["avars"]),
    ("honest", &["anest"]),
    ("of", &["av", "af"]),
    ("walk", &["vok"]),
    ("talk", &["tok"]),
    ("half", &["haf"]),
    ("calm", &["kam"]),
    ("could", &["kud"]),
    ("would", &["vud"]),
    ("should", &["shud"]),
    ("listen", &["lisen"]),
    ("often", &["ofen", "often"]),
    ("answer", &["ansar"]),
    ("sword", &["sord"]),
    ("island", &["ailand"]),
    ("school", &["skul"]),
    ("schools", &["skuls"]),
    ("schedule", &["shedyul", "skedyul"]),
    ("technology", &["teknolaji"]),
    ("technologies", &["teknolajis"]),
    ("technical", &["teknikal"]),
    ("technique", &["teknik"]),
    ("techniques", &["tekniks"]),
    ("character", &["karakter"]),
    ("characters", &["karakters"]),
    ("chemistry", &["kemistri"]),
    ("chemical", &["kemikal"]),
    ("chemicals", &["kemikals"]),
    ("christmas", &["krismas"]),
    ("architecture", &["arkitekchar"]),
    ("architect", &["arkitekt"]),
    ("mechanical", &["mekanikal"]),
    ("chaos", &["keos"]),
    ("stomach", &["stamak"]),
    ("echo", &["eko"]),
    ("ache", &["ek"]),
    ("laugh", &["laf"]),
    ("enough", &["inaf"]),
    ("tough", &["taf"]),
    ("rough", &["raf"]),
    ("cough", &["kaf"]),
    ("debt", &["det"]),
    ("doubt", &["daut"]),
    ("receipt", &["risit"]),
    ("sign", &["sain"]),
    ("design", &["disain"]),
    ("foreign", &["foran"]),
    ("business", &["bisnes"]),
    ("women", &["vimen"]),
    ("sure", &["shur"]),
    ("sugar", &["shugar"]),
    ("people", &["pipal"]),
    ("some", &["sam"]),
    ("come", &["kam"]),
    ("done", &["dan"]),
    ("love", &["lav"]),
    ("money", &["mani"]),
    ("month", &["mant"]),
    ("son", &["san"]),
    ("front", &["frant"]),
    ("other", &["adar"]),
    ("another", &["anadar"]),
    ("mother", &["madar"]),
    ("work", &["vark"]),
    ("world", &["varld"]),
    ("word", &["vard"]),
    ("words", &["vards"]),
    ("was", &["vas"]),
    ("know", &["no"]),
    ("upon", &["apan"]),
    ("us", &["as"]),
    ("the", &["da", "di"]),
    ("this", &["dis"]),
    ("that", &["dat"]),
    ("they", &["de"]),
    ("there", &["der"]),
    ("where", &["ver"]),
    ("their", &["der"]),
    ("heart", &["hart"]),
    ("earth", &["art"]),
    ("early", &["arli"]),
    ("learn", &["larn"]),
    ("earn", &["arn"]),
    ("idea", &["aidiya"]),
    ("area", &["eriya"]),
];

pub fn is_exception(word: &str) -> bool {
    EXCEPTIONS.iter().any(|(w, _)| *w == word)
}

fn is_vowel_letter(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u')
}

fn nucleus(run: &str, long: bool) -> u16 {
    if long {
        return match run {
            "a" => E,
            "e" => I,
            "i" | "y" => AI,
            "o" => O,
            "u" => U,
            _ => A | E | I | O | U,
        };
    }
    match run {
        "a" => A | E | O,
        "e" => E | I | A,
        "i" => I | AI,
        "o" => O | A | U,
        "u" => U | A,
        "y" => I | AI,
        "ee" => I,
        "ea" => I | E,
        "eo" => I | O,
        "ei" | "ey" => E | I | AI,
        "eu" | "ew" => U,
        "ai" | "ay" => E | AI,
        "au" | "aw" => O | A | AU,
        "oo" => U | O,
        "oa" | "oe" => O,
        "oi" | "oy" => OI,
        "ou" => AU | U | A | O,
        "ow" => AU | O,
        "ie" => I | AI | E,
        "ue" | "ui" => U | I,
        _ => A | E | I | O | U | AI | AU,
    }
}

fn push_all(variants: &mut [Vec<Unit>], units: &[Unit]) {
    for v in variants.iter_mut() {
        v.extend_from_slice(units);
    }
}

/// The spelling has two readings: keep both. Capped, so a long word cannot explode.
fn fork(variants: &mut Vec<Vec<Unit>>, choices: &[&[Unit]]) {
    if variants.len() * choices.len() > 16 {
        push_all(variants, choices[0]);
        return;
    }
    let base = std::mem::take(variants);
    for v in base {
        for c in choices {
            let mut w = v.clone();
            w.extend_from_slice(c);
            variants.push(w);
        }
    }
}

fn spell_rules(word: &[u8]) -> Vec<Vec<Unit>> {
    use Unit::{C, V};
    let n = word.len();
    let mut out: Vec<Vec<Unit>> = vec![Vec::new()];
    let at = |i: usize| -> u8 { if i < n { word[i] } else { 0 } };
    let rest = |i: usize| -> &[u8] { &word[i.min(n)..] };
    // A final "e" that is not said: "make", "time". The vowel before is then said long.
    let has_vowel_before = |i: usize| word[..i].iter().any(|&b| is_vowel_letter(b) || b == b'y');
    let mut silent: Option<usize> = None;
    if n > 2 && at(n - 1) == b'e' && !is_vowel_letter(at(n - 2)) && has_vowel_before(n - 2) {
        silent = Some(n - 1);
    } else if n > 3 && !is_vowel_letter(at(n - 3)) && has_vowel_before(n - 3) {
        // "makes" and "liked", but not "boxes" or "wanted".
        let plural =
            rest(n - 2) == b"es" && !matches!(at(n - 3), b's' | b'z' | b'x' | b'h' | b'g' | b'c');
        let past = rest(n - 2) == b"ed" && !matches!(at(n - 3), b't' | b'd');
        if plural || past {
            silent = Some(n - 2);
        }
    }
    let mut i = 0;
    if n > 1 {
        match &word[..2] {
            b"kn" | b"gn" | b"pn" | b"wr" | b"ps" => i = 1,
            _ => {}
        }
    }
    // "use", "unit", "usual" start with "yu"; "under" and "up" do not.
    if n > 2 && at(0) == b'u' && !is_vowel_letter(at(1)) && is_vowel_letter(at(2)) {
        push_all(&mut out, &[C('y'), V(U)]);
        i = 1;
    }
    while i < n {
        if silent == Some(i) {
            i += 1;
            continue;
        }
        let b = at(i);
        let r = rest(i);
        if r.starts_with(b"stion") {
            // "question" is written with either sibilant before the "ch": క్వశ్చన్.
            fork(&mut out, &[&[C('s'), C('c')], &[C('S'), C('c')]]);
            push_all(&mut out, &[V(A), C('n')]);
            i += 5;
        } else if r.starts_with(b"tion") {
            push_all(&mut out, &[C('S'), V(A), C('n')]);
            i += 4;
        } else if r.starts_with(b"sion") {
            let after_vowel = i > 0 && is_vowel_letter(at(i - 1));
            push_all(
                &mut out,
                &[C(if after_vowel { 'j' } else { 'S' }), V(A), C('n')],
            );
            i += 4;
        } else if r.starts_with(b"cial") || r.starts_with(b"tial") {
            push_all(&mut out, &[C('S'), V(A), C('l')]);
            i += 4;
        } else if r.starts_with(b"tious") || r.starts_with(b"cious") {
            push_all(&mut out, &[C('S'), V(A), C('s')]);
            i += 5;
        } else if r.starts_with(b"ture") {
            push_all(&mut out, &[C('c'), V(A), C('r')]);
            i += 4;
        } else if i > 0 && r.starts_with(b"sure") {
            fork(
                &mut out,
                &[&[C('S'), V(A), C('r')], &[C('j'), V(A), C('r')]],
            );
            i += 4;
        } else if r.starts_with(b"tch") {
            push_all(&mut out, &[C('c')]);
            i += 3;
        } else if r.starts_with(b"ch") {
            fork(&mut out, &[&[C('c')], &[C('k')]]);
            i += 2;
        } else if r.starts_with(b"ck") {
            push_all(&mut out, &[C('k')]);
            i += 2;
        } else if r.starts_with(b"ph") {
            push_all(&mut out, &[C('f')]);
            i += 2;
        } else if r.starts_with(b"sh") {
            push_all(&mut out, &[C('S')]);
            i += 2;
        } else if r.starts_with(b"th") {
            fork(&mut out, &[&[C('t')], &[C('d')]]);
            i += 2;
        } else if r.starts_with(b"wh") {
            push_all(&mut out, &[C('v')]);
            i += 2;
        } else if r.starts_with(b"gh") {
            if i == 0 {
                push_all(&mut out, &[C('g')]);
            }
            i += 2;
        } else if r.starts_with(b"dg") {
            push_all(&mut out, &[C('j')]);
            i += 2;
        } else if r.starts_with(b"gg") && matches!(at(i + 2), b'e' | b'i' | b'y') {
            fork(&mut out, &[&[C('j')], &[C('g')]]);
            i += 2;
        } else if r == b"que" {
            push_all(&mut out, &[C('k')]);
            i += 3;
        } else if r.starts_with(b"qu") {
            push_all(&mut out, &[C('k'), C('v')]);
            i += 2;
        } else if r == b"mb" {
            push_all(&mut out, &[C('m')]);
            i += 2;
        } else if is_vowel_letter(b) || (b == b'y' && i > 0 && !is_vowel_letter(at(i + 1))) {
            // A run of vowel letters, with a closing y or w ("day", "now").
            let mut j = i + 1;
            while j < n
                && silent != Some(j)
                && (is_vowel_letter(at(j))
                    || (matches!(at(j), b'y' | b'w') && !is_vowel_letter(at(j + 1))))
            {
                j += 1;
            }
            let run = std::str::from_utf8(&word[i..j]).unwrap_or("");
            // vowel, one consonant, silent e: the vowel is long in "make" and "time". In longer
            // words ("office", "notice") it may be either.
            let magic = run.len() == 1 && silent == Some(j + 1) && at(n - 1) == b'e';
            let long = magic && !word[..i].iter().any(|&b| is_vowel_letter(b));
            // "radio", "video", "media": i or e before a, o or u is often said with a y between.
            let glide = run.len() == 2
                && matches!(&run.as_bytes()[0], b'i' | b'e')
                && matches!(&run.as_bytes()[1], b'a' | b'o' | b'u')
                && !matches!(run, "ea" | "eo" | "eu");
            let closing_w = j == n && run.len() > 1 && run.ends_with('w');
            if closing_w {
                // "now" is నౌ, or a short a and then వ్: నవ్.
                let set = nucleus(run, false);
                fork(&mut out, &[&[V(set)], &[V(set | A), C('v')]]);
            } else if glide || matches!(run, "eo") {
                let first = nucleus(&run[..1], false);
                let second = nucleus(&run[1..], false);
                fork(
                    &mut out,
                    &[&[V(first), C('y'), V(second)], &[V(nucleus(run, false))]],
                );
            } else if magic && !long {
                push_all(&mut out, &[V(nucleus(run, false) | nucleus(run, true))]);
            } else {
                push_all(&mut out, &[V(nucleus(run, long))]);
            }
            i = j;
        } else {
            let unit = match b {
                b'c' => Some(C(if matches!(at(i + 1), b'e' | b'i' | b'y') {
                    's'
                } else {
                    'k'
                })),
                b'g' if matches!(at(i + 1), b'e' | b'i' | b'y') => {
                    fork(&mut out, &[&[C('j')], &[C('g')]]);
                    None
                }
                b'q' => Some(C('k')),
                b'x' if i == 0 => Some(C('s')),
                b'x' => {
                    fork(
                        &mut out,
                        &[&[C('k'), C('s')], &[C('g'), C('j')], &[C('k'), C('S')]],
                    );
                    None
                }
                b'z' => Some(C('s')),
                b'w' => Some(if i == 0 || is_vowel_letter(at(i + 1)) {
                    C('v')
                } else {
                    V(U)
                }),
                b'y' => Some(C('y')),
                b'b' | b'd' | b'f' | b'g' | b'h' | b'j' | b'k' | b'l' | b'm' | b'n' | b'p'
                | b'r' | b's' | b't' | b'v' => Some(C(b as char)),
                _ => None,
            };
            if let Some(u) = unit {
                push_all(&mut out, &[u]);
            }
            i += 1;
        }
    }
    out
}

/// The possible sounds of an English word; empty if it has no letters.
pub fn english(word: &str) -> Vec<Sound> {
    let w: String = word
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_ascii_lowercase())
        .collect();
    if w.is_empty() {
        return Vec::new();
    }
    let spellings: Vec<&str> = EXCEPTIONS
        .iter()
        .find(|(e, _)| *e == w)
        .map_or_else(|| vec![w.as_str()], |(_, r)| r.to_vec());
    let mut out: Vec<Sound> = Vec::new();
    for s in spellings {
        for units in spell_rules(s.as_bytes()) {
            let sound = reduce(&units);
            if !out.contains(&sound) {
                out.push(sound);
            }
        }
    }
    out
}

/// Does this Telugu or Devanagari word sound like this English word?
pub fn native_is_english(native_word: &str, english_word: &str) -> bool {
    let e = english(english_word);
    native(native_word)
        .iter()
        .any(|n| e.iter().any(|e| matches(n, e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yes(native: &str, english: &str) {
        assert!(
            native_is_english(native, english),
            "{native} should sound like {english}: {:?} {:?}",
            super::native(native),
            super::english(english)
        );
    }

    fn no(native: &str, english: &str) {
        assert!(
            !native_is_english(native, english),
            "{native} should not sound like {english}"
        );
    }

    #[test]
    fn worked_by_hand() {
        // report = r i p ō r ṭ, so consonants r p r t, the same in all three writings.
        assert_eq!(super::native("రిపోర్ట్")[0].skeleton, "rprt");
        assert_eq!(super::native("रिपोर्ट")[0].skeleton, "rprt");
        assert_eq!(super::english("report")[0].skeleton, "rprt");
        yes("రిపోర్ట్", "report");
        yes("रिपोर्ट", "report");
        // bill = b l; బాల = b ā l a, "a girl": same consonants, but two vowels against one.
        assert_eq!(super::native("బాల")[0].skeleton, "bl");
        assert_eq!(super::english("bill")[0].skeleton, "bl");
        no("బాల", "bill");
        yes("బిల్", "bill");
        yes("బాల్", "ball");
        // బస్సు is how Telugu writes "bus": the closing u is added, and the s doubled.
        yes("బస్సు", "bus");
        yes("కారు", "car");
        yes("కార్", "car");
        no("కూర", "car");
    }

    #[test]
    fn common_loans_in_telugu() {
        for (n, e) in [
            ("మేనేజ్మెంట్", "management"),
            ("టెక్నాలజీ", "technology"),
            ("ఇన్ఫర్మేషన్", "information"),
            ("కంప్యూటర్", "computer"),
            ("మీటింగ్", "meeting"),
            ("ఆఫీస్", "office"),
            ("ప్రోగ్రాం", "program"),
            ("స్కూల్", "school"),
            ("సెండ్", "send"),
            ("టీమ్", "team"),
            ("వీడియో", "video"),
            ("ఇంటర్నెట్", "internet"),
            ("డేటా", "data"),
            ("క్వశ్చన్", "question"),
            ("టైం", "time"),
            ("సిస్టమ్", "system"),
            ("యూనివర్సిటీ", "university"),
            ("టూల్స్", "tools"),
        ] {
            yes(n, e);
        }
    }

    #[test]
    fn common_loans_in_hindi() {
        for (n, e) in [
            ("मैनेजमेंट", "management"),
            ("टेक्नोलॉजी", "technology"),
            ("इन्फॉर्मेशन", "information"),
            ("कंप्यूटर", "computer"),
            ("मीटिंग", "meeting"),
            ("ऑफिस", "office"),
            ("प्रोग्राम", "program"),
            ("स्कूल", "school"),
            ("सेंड", "send"),
            ("टीम", "team"),
            ("वीडियो", "video"),
            ("इंटरनेट", "internet"),
            ("डेटा", "data"),
            ("सिस्टम", "system"),
            ("टूल्स", "tools"),
            ("ज़ीरो", "zero"),
            ("जीरो", "zero"),
        ] {
            yes(n, e);
        }
    }

    #[test]
    fn native_words_that_are_not_these_english_words() {
        no("భాగం", "program");
        no("कहा", "car");
        no("पानी", "pin");
        no("लोग", "leg");
        yes("ఫోన్", "phone");
    }

    #[test]
    fn spellings_seen_in_the_tuning_half() {
        for (n, e) in [
            ("హెయిర్", "hair"),
            ("యాక్సెస్", "access"),
            ("యాక్సిడెంట్", "accident"),
            ("లగ్జరీ", "luxury"),
            ("డ్యూయల్", "dual"),
            ("బ్లడీయెస్ట్", "bloodiest"),
            ("నవ్", "now"),
            ("దేర్", "there"),
            ("एनवायरनमेंट", "environment"),
            ("एयरलाइनर", "airliner"),
            ("डायनोसॉर", "dinosaur"),
        ] {
            yes(n, e);
        }
        // Still different words.
        no("పులి", "pull");
        no("खून", "huhne");
    }

    #[test]
    fn english_variants() {
        assert!(super::english("garage").len() > 1);
        assert_eq!(super::english("nature")[0].skeleton, "ncr");
        assert_eq!(super::english("know")[0].skeleton, "n");
        assert_eq!(super::english("night")[0].skeleton, "nt");
        assert_eq!(super::english("use")[0].skeleton, "ys");
        assert!(super::english("123").is_empty());
    }
}
