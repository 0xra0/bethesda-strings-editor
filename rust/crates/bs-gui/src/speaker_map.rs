//! Port of `gui/speaker_map.py` — turns a raw Wwise voice-type folder name
//! (`npcfsarahmorgan`, `crimsonfleetfemale03`, `cr_…`, `robotmodela…`) into a
//! human-friendly speaker description: name, gender, faction, category.
//!
//! The parser is deliberately forgiving: it recovers structure (gender,
//! faction, category) for the long tail and uses [`NAMED_NPCS`] for confident,
//! properly spaced spellings of major characters. Pure Python-free port: no
//! game files needed.

pub const CAT_NAMED: &str = "Named character";
pub const CAT_GENERIC: &str = "Generic NPC";
pub const CAT_CROWD: &str = "Crowd (background)";
pub const CAT_ANNOUNCER: &str = "Announcer / system";
pub const CAT_CREATURE: &str = "Creature";
pub const CAT_ROBOT: &str = "Robot";
pub const CAT_PLAYER: &str = "Player";
pub const CAT_EXPRESSIONS: &str = "Non-verbal (expressions)";
pub const CAT_TEST: &str = "Test / non-dialogue";
pub const CAT_UNKNOWN: &str = "Unknown";

fn gender_word(letter: &str) -> &'static str {
    match letter {
        "f" => "female",
        "m" => "male",
        "x" => "neutral",
        _ => "",
    }
}

/// Content-pack prefixes that wrap an otherwise normal voice type.
const CONTENT_PACKS: &[(&str, &str)] = &[
    ("sfbgs001", "Shattered Space"),
    ("sfbgs003", "SFBGS003"),
    ("sfbgs004", "SFBGS004"),
    ("sfbgs00d", "SFBGS00D"),
    ("sfbgs022", "SFBGS022"),
    ("sfbgs050", "SFBGS050"),
    ("sffl", "SFFL"),
    ("sfter", "SFTER"),
    ("sfta00", "SFTA00"),
    ("sfta", "SFTA"),
    ("eaw", "EAW"),
    ("staryard", "Staryard"),
];

/// Faction stem → friendly faction label (generic voice types).
const FACTION_LABELS: &[(&str, &str)] = &[
    ("crimsonfleet", "Crimson Fleet"),
    ("freestarsecurity", "Freestar Collective Security"),
    ("neonsecurity", "Neon Security"),
    ("ucsecurity", "UC Security"),
    ("marine", "UC Marine"),
    ("merc", "Mercenary"),
    ("pirate", "Pirate"),
    ("spacer", "Spacer"),
    ("ecliptic", "Ecliptic"),
    ("varuun", "House Va'ruun"),
    ("varuunzealot", "Va'ruun Zealot"),
    ("varuunguard", "Va'ruun Guard"),
    ("varuungeneric", "Va'ruun Citizen"),
    ("varuungenericchild", "Va'ruun Child"),
    ("seokguh", "Seokguh"),
    ("thefirst", "The First"),
    ("starborn", "Starborn"),
    ("vortexphantom", "Vortex Phantom"),
    ("terran", "Terran"),
    ("terrangeneric", "Terran"),
    ("redeemed", "Redeemed"),
    ("human", "Human"),
    ("generic", "Generic citizen"),
    ("genericcrowd", "Crowd"),
];

/// Curated proper names for major characters, keyed by the name part that
/// follows the `npc<gender>` prefix.
pub const NAMED_NPCS: &[(&str, &str)] = &[
    // Constellation / companions
    ("sarahmorgan", "Sarah Morgan"),
    ("barrett", "Barrett"),
    ("andreja", "Andreja"),
    ("samcoe", "Sam Coe"),
    ("coracoe", "Cora Coe"),
    ("walterstroud", "Walter Stroud"),
    ("vasco", "Vasco"),
    // Major quest / faction characters
    ("hadrian", "Hadrian"),
    ("claralyon", "Clara Lyon"),
    ("deliahstuart", "Delilah Stuart"),
    ("delilahstuart", "Delilah Stuart"),
    ("ameliaearhart", "Amelia Earhart"),
    ("adalovelace", "Ada Lovelace"),
    ("amanirenas", "Amanirenas"),
    ("amenirenas", "Amanirenas"),
    ("demeterduncan", "Demeter Duncan"),
    ("dianabrackenridge", "Diana Brackenridge"),
    ("gennadyayton", "Gennady Ayton"),
    ("owendexler", "Owen Dexler"),
    ("tomisarkadic", "Tomis Arkadic"),
    ("yannicklegrande", "Yannick Legrande"),
    ("alexshadid", "Alex Shadid"),
    ("frankrenick", "Frank Renick"),
    ("eliascartwright", "Elias Cartwright"),
    ("emilycartwright", "Emily Cartwright"),
    ("karsonendler", "Karson Endler"),
    ("autumnmacmillan", "Autumn MacMillan"),
    ("deputymacintyre", "Deputy MacIntyre"),
    ("jivantabedi", "Jivan Tabedi"),
    ("yuegarcia", "Yue Garcia"),
    ("ularuchen", "Ularu Chen"),
    ("walterstroud2", "Walter Stroud"),
    ("abigailmorgan", "Abigail Morgan"),
    ("heller", "Heller"),
    ("coopercarr", "Cooper Carr"),
    ("imogene", "Imogene Salzo"),
    ("imogenesalzo", "Imogene Salzo"),
    ("marcoschen", "Marcos Chen"),
    ("ularu", "Ularu Chen"),
    ("vladimirsall", "Vladimir Sall"),
    ("noelle", "Noel"),
    ("matteokhatri", "Matteo Khatri"),
    ("andromedakepler", "Andromeda Kepler"),
    ("moaragawa", "Moara Gawa"),
    ("keller", "Keller"),
    ("rosie", "Rosie Tannehill"),
];

fn named_lookup(key: &str) -> Option<&'static str> {
    NAMED_NPCS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// Human-friendly description of a dialogue speaker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakerInfo {
    /// best label, e.g. "Sarah Morgan" or "Crimson Fleet — Female 01"
    pub display_name: String,
    /// "female" | "male" | "neutral" | ""
    pub gender: String,
    /// "" for named/unknown speakers
    pub faction: String,
    /// one of the `CAT_*` constants
    pub category: String,
    pub is_named: bool,
    pub is_cut: bool,
    /// content-pack label, "" for base game
    pub source: String,
    pub raw: String,
}

/// Capitalize the first letter (concatenated names can't be word-split).
fn title_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn capitalize(word: &str) -> String {
    title_name(word)
}

fn title_case_words(text: &str) -> String {
    text.split_whitespace()
        .map(capitalize)
        .collect::<Vec<_>>()
        .join(" ")
}

struct Base<'a> {
    raw: &'a str,
    source: &'a str,
    is_cut: bool,
}

fn info(
    base: &Base<'_>,
    display: String,
    gender: &str,
    faction: &str,
    category: &str,
    named: bool,
) -> SpeakerInfo {
    SpeakerInfo {
        display_name: display,
        gender: gender.to_string(),
        faction: faction.to_string(),
        category: category.to_string(),
        is_named: named,
        is_cut: base.is_cut,
        source: base.source.to_string(),
        raw: base.raw.to_string(),
    }
}

fn describe_generic(stem: &str, gender: &str, suffix: &str, base: &Base<'_>) -> SpeakerInfo {
    let faction = FACTION_LABELS
        .iter()
        .find(|(k, _)| *k == stem)
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| {
            if stem.is_empty() {
                "Generic".to_string()
            } else {
                title_name(stem)
            }
        });
    let gender_cap = capitalize(gender);
    let mut category = CAT_GENERIC;
    let s = suffix.trim_matches('_');

    let descriptor: String = if s.is_empty() {
        gender_cap.clone()
    } else if s.chars().all(|c| c.is_ascii_digit()) {
        crate::trf!("{gender_cap} {s}", gender_cap = gender_cap, s = s)
    } else if let Some(accent) = s.strip_prefix("accent_") {
        crate::trf!("{gender_cap}, {arg0} accent", gender_cap = gender_cap, arg0 = title_case_words(&accent.replace('_', " ")))
    } else if s.starts_with("childfiveyearold") {
        crate::trf!("{gender_cap} child (5 yo)", gender_cap = gender_cap)
    } else if let Some(tail) = s.strip_prefix("child") {
        if tail.is_empty() {
            crate::trf!("{gender_cap} child", gender_cap = gender_cap)
        } else {
            crate::trf!("{gender_cap} child {tail}", gender_cap = gender_cap, tail = tail)
        }
    } else if s == "old" {
        crate::trf!("Elderly {gender}", gender = gender)
    } else if s == "youngadult" {
        crate::trf!("Young adult {gender}", gender = gender)
    } else if s == "rough" {
        crate::trf!("{gender_cap}, rough", gender_cap = gender_cap)
    } else if s == "eventoned" {
        crate::trf!("{gender_cap}, even-toned", gender_cap = gender_cap)
    } else if s.starts_with("expressions") {
        category = CAT_EXPRESSIONS;
        gender_cap.clone()
    } else {
        crate::trf!("{gender_cap} ({s})", gender_cap = gender_cap, s = s)
    };

    let mut faction = faction;
    if stem == "crowd" || stem.starts_with("genericcrowd") {
        category = CAT_CROWD;
        let accent = stem.strip_prefix("genericcrowd").unwrap_or("");
        faction = if accent.is_empty() {
            "Crowd".to_string()
        } else {
            crate::trfp!("Crowd ({})", capitalize(accent))
        };
    }

    let display = crate::trf!("{faction} — {descriptor}", faction = faction, descriptor = descriptor);
    info(base, display, gender, &faction, category, false)
}

/// Describe the speaker behind a raw voice-type folder name.
pub fn describe_voice_type(voice_type: &str) -> SpeakerInfo {
    let raw = voice_type;
    let mut s = raw.trim().to_lowercase();

    // Strip a content-pack prefix, remembering the source.
    let mut source = String::new();
    for (tag, label) in CONTENT_PACKS {
        let prefix = crate::trf!("{tag}_", tag = tag);
        // `sfta` must not swallow `sfta00_`; longest match wins because the
        // table lists `sfta00` before `sfta`.
        if s.starts_with(&prefix) {
            source = label.to_string();
            s = s[prefix.len()..].to_string();
            break;
        }
    }

    // Cut / unused content marker.
    let mut is_cut = false;
    if s.starts_with("_cut_") || s.starts_with("cut_") {
        is_cut = true;
        s = s
            .trim_start_matches('_')
            .strip_prefix("cut_")
            .unwrap_or_else(|| s.trim_start_matches('_'))
            .to_string();
    }

    let base = Base {
        raw,
        source: &source,
        is_cut,
    };

    if s.is_empty() {
        return info(&base, title_name(raw), "", "", CAT_UNKNOWN, false);
    }

    // ── Non-dialogue / test / dev assets ──
    if s.starts_with("test")
        || s.starts_with("soundeffects")
        || s.starts_with("videoactor")
        || s.contains("donotrecord")
        || s.contains("nolines")
        || s.contains("novoice")
        || s.contains("sfxnovoice")
    {
        return info(&base, title_name(&s), "", "", CAT_TEST, false);
    }

    // ── Creatures (alien fauna — no real speaker) ──
    if s.starts_with("cr_") || starts_creature(&s) {
        return info(&base, "Creature".into(), "", "", CAT_CREATURE, false);
    }

    // ── Announcers / PA / ship systems ──
    if let Some(rest) = s.strip_prefix("announcer") {
        // f/female and m/male collapse to the same gender word
        let gender = if rest.starts_with('f') {
            "female"
        } else if rest.starts_with('m') {
            "male"
        } else {
            ""
        };
        return info(
            &base,
            "Announcer / system voice".into(),
            gender,
            "",
            CAT_ANNOUNCER,
            false,
        );
    }

    // ── Robots ──
    if let Some(rest) = s.strip_prefix("robot") {
        // `model[a-z]?` consumes only the one-letter model designation so a
        // trailing name (e.g. "vasco") survives instead of being eaten.
        let tail = strip_robot_prefix(rest);
        let name = if tail.is_empty() || tail == "generic" {
            String::new()
        } else {
            named_lookup(&tail)
                .map(str::to_string)
                .unwrap_or_else(|| title_name(&tail))
        };
        let display = if name.is_empty() {
            "Robot".to_string()
        } else {
            crate::trf!("Robot ({name})", name = name)
        };
        return info(&base, display, "", "", CAT_ROBOT, false);
    }

    // ── Player ──
    if s.starts_with("playervoice") || s.starts_with("npcxotherplayer") {
        let gender = find_gender_word(&s);
        return info(
            &base,
            "Player character".into(),
            &gender,
            "",
            CAT_PLAYER,
            false,
        );
    }

    // ── Unity voices (special) ──
    if s.starts_with("unityvoice") {
        let gender = find_gender_word(&s);
        return info(&base, "The Unity".into(), &gender, "", CAT_NAMED, true);
    }

    // ── Named NPCs: npc<gender><name> or npc<name> ──
    // Handled before the generic matcher so a name starting with f/m/x
    // (e.g. "npcfrankrenick") isn't mis-split into gender+name.
    if let Some(rest) = s.strip_prefix("npc") {
        let rest = rest.to_string();
        if let Some(full) = named_lookup(&rest) {
            return info(&base, full.into(), "", "", CAT_NAMED, true);
        }
        let first = &rest[..1.min(rest.len())];
        if !first.is_empty() && matches!(first, "f" | "m" | "x") && rest.len() > 1 {
            let gender = gender_word(first).to_string();
            let name_key = &rest[1..];
            let display = named_lookup(name_key)
                .map(str::to_string)
                .unwrap_or_else(|| title_name(name_key));
            return info(&base, display, &gender, "", CAT_NAMED, true);
        }
        let display = named_lookup(&rest)
            .map(str::to_string)
            .unwrap_or_else(|| title_name(&rest));
        return info(&base, display, "", "", CAT_NAMED, true);
    }

    // ── Generic faction + gender + variant ──
    if let Some((stem, gword, suffix)) = split_gender(&s) {
        let gword = if gword == "nonbinary" {
            "neutral"
        } else {
            gword
        };
        let stem = strip_scene_code(&stem);
        let stem = if stem.is_empty() {
            "generic".to_string()
        } else {
            stem
        };
        return describe_generic(&stem, gword, &suffix, &base);
    }

    // ── Fallback ──
    info(&base, title_name(&s), "", "", CAT_UNKNOWN, false)
}

fn starts_creature(s: &str) -> bool {
    if !s.starts_with("cr") {
        return false;
    }
    for suffix in [
        "ocopedea",
        "octopedea",
        "hexapoda",
        "mantida",
        "mantaa",
        "floatera",
        "hoppera",
        "terrormorph",
        "quadrupeda",
        "quadrupedb",
        "bipeda",
        "swimmera",
        "larvaa",
    ] {
        if s[2..].starts_with(suffix) {
            return true;
        }
    }
    false
}

/// Consume `model<a>` / `mini…` / `simulated…` after "robot", returning the tail.
fn strip_robot_prefix(rest: &str) -> String {
    let mut r = rest;
    if let Some(after) = r.strip_prefix("model") {
        // one optional letter model designation
        if let Some(c) = after.chars().next() {
            if c.is_ascii_alphabetic() {
                r = &after[1..];
            } else {
                r = after;
            }
        } else {
            r = after;
        }
    } else if let Some(after) = r.strip_prefix("mini") {
        r = after.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    } else if let Some(after) = r.strip_prefix("simulated") {
        r = after.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    }
    r.to_string()
}

fn find_gender_word(s: &str) -> String {
    for word in ["nonbinary", "female", "male"] {
        if s.contains(word) {
            return if word == "nonbinary" {
                "neutral".to_string()
            } else {
                word.to_string()
            };
        }
    }
    String::new()
}

/// Split `<stem><female|male|nonbinary><suffix>`.
fn split_gender(s: &str) -> Option<(String, &str, String)> {
    for word in ["nonbinary", "female", "male"] {
        if let Some(idx) = s.find(word) {
            return Some((
                s[..idx].to_string(),
                word,
                s[idx + word.len()..].to_string(),
            ));
        }
    }
    None
}

/// Strip stray leading scene codes like `lc08_`, `ms01_`, `r03_`.
fn strip_scene_code(stem: &str) -> String {
    let mut rest = stem;
    while let Some(underscore) = rest.find('_') {
        let code = &rest[..underscore];
        let mut chars = code.chars();
        let first = chars.next();
        let ok = match first {
            Some(c) if c.is_ascii_lowercase() => {
                let remaining: String = chars.collect();
                let has_digit = remaining.chars().any(|c| c.is_ascii_digit());
                let all_ok = remaining
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
                has_digit && all_ok && code.len() <= 5
            }
            _ => false,
        };
        if !ok {
            break;
        }
        rest = &rest[underscore + 1..];
    }
    rest.to_string()
}

/// Describe several voice types, de-duplicating by display name (stable order).
pub fn describe_voice_types<S: AsRef<str>>(voice_types: &[S]) -> Vec<SpeakerInfo> {
    let mut out: Vec<SpeakerInfo> = Vec::new();
    for vt in voice_types {
        let info = describe_voice_type(vt.as_ref());
        if !out.iter().any(|i| i.display_name == info.display_name) {
            out.push(info);
        }
    }
    out
}
