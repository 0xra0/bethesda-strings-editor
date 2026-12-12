//! Port of the prompt system in `gui/ollama_worker.py` — the three-layer
//! system prompt (universal rules, per-target style rule, pair notes/examples),
//! the tuning dials, the player-gender directive, and fix (proofreader) mode.
//!
//! All backends route through [`TranslationRequest::to_system_prompt`], so the
//! Ollama, Claude API and Claude Code CLI paths honour the same customizations.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::poison;

// ── language display names ───────────────────────────────────────────────────

pub fn lang_display(lang: &str) -> &str {
    match lang {
        "en" => "English",
        "de" => "German",
        "es" => "Spanish",
        "fr" => "French",
        "it" => "Italian",
        "ja" => "Japanese",
        "ko" => "Korean",
        "pl" => "Polish",
        "ptbr" => "Portuguese (Brazil)",
        "zhhans" => "Chinese (Simplified)",
        "cs" => "Czech",
        "ru" => "Russian",
        "uk" => "Ukrainian",
        other => other,
    }
}

// ── Rule 1: per-target style ─────────────────────────────────────────────────

/// The built-in Rule 1 (style/register) for a target language.
pub fn default_style_rule(target_lang: &str) -> String {
    let tgt_name = lang_display(target_lang);
    const FALLBACK: &str = "Write natural, polished {tgt} appropriate to Starfield's \
         NASApunk sci-fi setting. Match the register: formal stays formal, \
         casual stays casual.";
    let static_arm: &str = match target_lang {
        "de" => {
            "Write formal Standard German (Hochdeutsch). Use 'Sie' when the source is \
             formal, 'du' for casual dialogue. Preserve Starfield's NASApunk tone — \
             technical, precise, modern. Technical readouts use present tense \
             ('Systeme normal'). Avoid unnecessary Anglicisms."
        }
        "es" => {
            "Write neutral Latin-American Spanish (avoid strong regional markers). \
             Use 'tú' for casual address, 'usted' when the source is formal. \
             Technical readouts use present tense. Avoid unnecessary Anglicisms."
        }
        "fr" => {
            "Write standard French (fr-FR). Use 'vous' when the source is formal, \
             'tu' for casual dialogue. Preserve Starfield's NASApunk tone — precise \
             and modern. Technical readouts use present tense ('Systèmes normaux'). \
             Avoid unnecessary Anglicisms."
        }
        "it" => {
            "Write standard Italian appropriate to Starfield's NASApunk sci-fi tone. \
             Use 'lei' (formal) or 'tu' (informal) matching the source register. \
             Technical readouts use present tense. Avoid unnecessary Anglicisms."
        }
        "ja" => {
            "Write Japanese appropriate to Starfield's sci-fi tone. \
             Use polite form (です/ます) for UI labels and system messages; \
             match the register (丁寧語/普通体) of the source for dialogue. \
             Use katakana for sci-fi terms and proper nouns (e.g. ニューアトランティス). \
             Technical readouts use present tense (システム正常)."
        }
        "ko" => {
            "Write Korean appropriate to Starfield's sci-fi tone. \
             Use formal polite endings (합쇼체/해요체) for UI labels, system messages, \
             and NPC dialogue unless the source is clearly casual. \
             Render sci-fi proper nouns in Hangul transliteration \
             (e.g. 뉴 애틀랜티스 for New Atlantis, 사라 for Sarah). \
             Technical readouts use present tense (시스템 정상). \
             Avoid unnecessary English loanwords when a natural Korean equivalent exists. \
             Choose particle allomorphs by the 받침 (final consonant) of the syllable \
             they attach to: with a 받침 use 은/이/을/과/으로 (사람은, 사람이, 사람을), \
             without one use 는/가/를/와/로 (나는, 내가, 나를). A ㄹ 받침 takes 로, not \
             으로 (서울로). For a Latin acronym or number, decide from how it is READ \
             ALOUD in Hangul, not from its Latin spelling: O2 reads 오투 and 투 has no \
             받침, so write O2는/O2를/O2가; SFSE reads 에스에프에스이 and 이 has no 받침, \
             so write SFSE는; H3 read as 에이치삼 ends in 삼, whose ㅁ is a 받침, so write \
             H3은/H3을/H3이. When a particle follows a placeholder whose value is only \
             known at run time (<Alias=…>, <mag>, %s, {name}), its 받침 is unknowable, \
             so write BOTH forms: <Alias=Player>은(는), %s이(가), <mag>을(를), (으)로."
        }
        "pl" => {
            "Write standard Polish with correct grammatical gender and case agreement. \
             Match the source register: formal stays formal, casual stays casual. \
             Technical readouts use present tense. Avoid unnecessary Anglicisms."
        }
        "ptbr" => {
            "Write Brazilian Portuguese (pt-BR). Use 'você' for direct address. \
             Match the source register. Technical readouts use present tense. \
             Prefer established Brazilian Starfield localization vocabulary."
        }
        "zhhans" => {
            "Write Simplified Chinese (简体中文) using modern standard Mandarin. \
             UI labels and system messages should be concise; dialogue should match \
             the source register. Technical readouts use present tense. \
             Use standard game-localization sci-fi terminology."
        }
        "ru" => {
            "Write standard Russian matching the source register (formal stays formal, \
             casual stays casual). Technical readouts use present tense ('Системы в норме'). \
             Avoid excessive Anglicisms; prefer established Russian game-localization vocabulary."
        }
        "uk" => {
            "Write authentic, distinctly Ukrainian — not a transliteration of Russian. \
             The output MUST be entirely Ukrainian: never leave a Russian word or a \
             Russian-only letter (ы, э, ё, ъ) in the result. \
             Use Ukrainian-specific vocabulary where it diverges from Russian \
             (наразі not сейчас, завдяки not благодаря, але not однако, \
             щоб not чтобы, тільки not только, між not между, тут not здесь). \
             Technical readouts use present tense ('Системи в нормі'). \
             Keep the ти/ви (informal/formal «you») register consistent: choose informal ти \
             or formal ви to match the source's tone and the speaker's relationship to the \
             listener, and never mix ти-forms and ви-forms — including the possessives \
             твій/ваш — when addressing the same person. Keyed dialogue between close \
             companions and casual NPCs uses ти; officials, strangers, and UI/system prompts \
             to the player use ви. \
             Avoid magic/fantasy vocabulary and archaic phrasing in a sci-fi context. \
             Quotation marks: always use «» guillemets for Ukrainian (not \" or '). \
             ALWAYS close every opening « with a matching closing » — never leave « open. \
             Brand names already written in Cyrillic in the source (e.g. ТерраБрю, Чанкс, \
             Ксенофреш) MUST stay in Cyrillic in the translation — never switch them to their \
             English Latin-script spelling. \
             Do NOT insert explicit or parenthetical gender pronouns (він/вона, він(вона), \
             «він або вона») — Ukrainian marks gender through verb and adjective endings, so \
             choose the single form that best fits the context; if the referent's gender is \
             genuinely unknown, prefer neutral phrasing over naming a pronoun."
        }
        _ => {
            let _ = tgt_name;
            return FALLBACK.replace("{tgt}", tgt_name);
        }
    };
    static_arm.to_string()
}

// ── module-level customizations (installed from AppSettings) ─────────────────

#[derive(Default)]
struct Customizations {
    style_overrides: HashMap<String, String>,
    addendum: String,
    dials: Dials,
    player_gender: String,
}

static CUSTOMIZATIONS: Mutex<Option<Customizations>> = Mutex::new(None);

fn with_customizations<R>(f: impl FnOnce(&Customizations) -> R) -> R {
    let guard = poison::lock(&CUSTOMIZATIONS);
    let default = Customizations::default();
    let c = guard.as_ref().unwrap_or(&default);
    f(c)
}

/// Install the user's prompt customizations (from AppSettings).
///
/// `style_overrides` maps target-language code → replacement Rule 1; blank
/// values are ignored so a cleared box reverts to the built-in rule.
pub fn set_prompt_customizations(
    style_overrides: HashMap<String, String>,
    addendum: String,
    dials: Dials,
) {
    let mut guard = poison::lock(&CUSTOMIZATIONS);
    let mut c = guard.take().unwrap_or_default();
    c.style_overrides = style_overrides
        .into_iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .collect();
    c.addendum = addendum;
    c.dials = dials;
    *guard = Some(c);
}

/// Install the player gender (male/female/neutral; anything else clears it).
pub fn set_player_gender(value: &str) {
    let v = value.trim().to_lowercase();
    let mut guard = poison::lock(&CUSTOMIZATIONS);
    let mut c = guard.take().unwrap_or_default();
    c.player_gender = if matches!(v.as_str(), "male" | "female" | "neutral") {
        v
    } else {
        String::new()
    };
    *guard = Some(c);
}

pub fn get_player_gender() -> String {
    with_customizations(|c| c.player_gender.clone())
}

/// Snapshot of the customization state (copy-on-read, for the prompt editor).
pub fn get_prompt_customizations() -> (HashMap<String, String>, String, Dials) {
    with_customizations(|c| {
        (
            c.style_overrides.clone(),
            c.addendum.clone(),
            c.dials.clone(),
        )
    })
}

/// Rule 1 for a target language — the user override if set, else the default.
pub fn effective_style_rule(target_lang: &str) -> String {
    with_customizations(|c| match c.style_overrides.get(target_lang) {
        Some(o) if !o.trim().is_empty() => o.trim().to_string(),
        _ => default_style_rule(target_lang),
    })
}

// ── tuning dials ─────────────────────────────────────────────────────────────

/// One dial option: (key, label, instruction). An empty instruction = neutral.
pub type DialOption = (&'static str, &'static str, &'static str);

pub struct DialSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub multi: bool,
    pub default: &'static str,
    pub options: &'static [DialOption],
}

/// The tuning dials — single source of truth for the prompt builder and the
/// prompt-editor UI (so UI and prompt never drift).
pub static PROMPT_DIALS: &[DialSpec] = &[
    DialSpec {
        key: "style",
        label: "Language style",
        multi: false,
        default: "natural",
        options: &[
            ("natural", "Natural", ""),
            ("narrative", "Narrative / literary", "Favor a narrative, literary register — richer, more evocative phrasing where the source allows it."),
            ("functional", "Direct / functional", "Favor direct, functional phrasing — clear and concise, without embellishment."),
        ],
    },
    DialSpec {
        key: "formality",
        label: "Formality",
        multi: false,
        default: "standard",
        options: &[
            ("standard", "Standard", ""),
            ("informal", "Informal", "Lean informal in address and tone unless the context is clearly official."),
            ("formal", "Formal", "Lean formal in address and tone; avoid slang and contractions."),
        ],
    },
    DialSpec {
        key: "vocabulary",
        label: "Vocabulary",
        multi: false,
        default: "universe",
        options: &[
            ("universe", "Universe default", ""),
            ("standard", "Standard", "Use standard, everyday vocabulary; avoid rare or ornate words."),
            ("complex", "Complex / high", "Use a rich, elevated vocabulary where the source supports it."),
            ("simple", "Simple / direct", "Use simple, plain vocabulary; prefer short, common words."),
            ("technical", "Technical", "Prefer precise technical terminology; keep domain terms exact."),
        ],
    },
    DialSpec {
        key: "grammar",
        label: "Grammar",
        multi: false,
        default: "universe",
        options: &[
            ("universe", "Universe default", ""),
            ("standard", "Standard", "Use standard contemporary grammar and sentence structure."),
            ("formal", "Formal / archaic", "Use formal, slightly archaic grammar and constructions where fitting."),
            ("casual", "Casual / fluid", "Use casual, fluid grammar — contractions and looser sentence flow are fine."),
        ],
    },
    DialSpec {
        key: "expression",
        label: "Expression / localization",
        multi: true,
        default: "",
        options: &[
            ("keep_cultural", "Keep cultural references", "Keep cultural references from the source rather than replacing them."),
            ("translate_idioms", "Translate idioms", "Render idioms with an equivalent target-language idiom, not a literal gloss."),
            ("adapt_jokes", "Adapt jokes", "Adapt humor and wordplay so the joke lands in the target language, even if it must be reworded."),
            ("localize_refs", "Localize references", "Localize references (units, names, allusions) to what the target audience will recognize."),
        ],
    },
    DialSpec {
        key: "rigor",
        label: "Translation rigor",
        multi: false,
        default: "balanced",
        options: &[
            ("balanced", "Balanced", ""),
            ("fidelity", "Fidelity", "Prioritize fidelity to the source meaning over stylistic smoothness when the two conflict."),
            ("fluidity", "Fluidity", "Prioritize a smooth, fluent target reading over literal fidelity when the two conflict."),
            ("critical", "Critical", "Translate critically: resolve source ambiguity toward the most sensible in-context meaning and keep terminology internally consistent."),
            ("fast", "Fast", "Produce a direct, efficient translation without extra polish."),
        ],
    },
];

/// A dials snapshot: single-select keys map to an option key; multi-select
/// keys map to a list of checked option keys.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Dials {
    pub single: HashMap<String, String>,
    pub multi: HashMap<String, Vec<String>>,
}

impl Dials {
    pub fn get_single(&self, key: &str) -> Option<&str> {
        self.single.get(key).map(String::as_str)
    }
}

fn dial_instructions(key: &str) -> &'static HashMap<&'static str, &'static str> {
    static BUILD: std::sync::OnceLock<HashMap<&'static str, HashMap<&'static str, &'static str>>> =
        std::sync::OnceLock::new();
    BUILD
        .get_or_init(|| {
            PROMPT_DIALS
                .iter()
                .map(|d| (d.key, d.options.iter().map(|(k, _, i)| (*k, *i)).collect()))
                .collect()
        })
        .get(key)
        .unwrap_or(&EMPTY_DIAL_INSTRUCTIONS)
}

static EMPTY_DIAL_INSTRUCTIONS: std::sync::LazyLock<HashMap<&'static str, &'static str>> =
    std::sync::LazyLock::new(HashMap::new);

#[allow(dead_code)]
fn dial_default(key: &str) -> &'static str {
    PROMPT_DIALS
        .iter()
        .find(|d| d.key == key)
        .map(|d| d.default)
        .unwrap_or("")
}

fn dial_multi(key: &str) -> bool {
    PROMPT_DIALS
        .iter()
        .find(|d| d.key == key)
        .map(|d| d.multi)
        .unwrap_or(false)
}

/// Assemble the "Translation preferences" instruction block from the dials.
///
/// Only non-default single-select choices and checked multi-select options
/// contribute a line, so an all-default selection yields an empty string.
pub fn build_dials_prompt(dials: &Dials) -> String {
    let mut lines: Vec<String> = Vec::new();
    for spec in PROMPT_DIALS {
        let instructions = dial_instructions(spec.key);
        if spec.multi {
            if let Some(selected) = dials.multi.get(spec.key) {
                for opt_key in selected {
                    if let Some(instr) = instructions.get(opt_key.as_str()) {
                        if !instr.is_empty() {
                            lines.push(crate::trf!("- {instr}", instr = instr));
                        }
                    }
                }
            }
        } else if let Some(val) = dials.single.get(spec.key) {
            if !val.is_empty() && val != spec.default {
                if let Some(instr) = instructions.get(val.as_str()) {
                    if !instr.is_empty() {
                        lines.push(crate::trf!("- {instr}", instr = instr));
                    }
                }
            }
        }
        let _ = dial_multi(spec.key); // keep the helper used
    }
    if lines.is_empty() {
        return String::new();
    }
    format!("Translation preferences:\n{}", lines.join("\n"))
}

// ── player gender ────────────────────────────────────────────────────────────

/// Targets that inflect second-person address / player-referring words for
/// grammatical gender.
pub const GENDERED_TARGETS: [&str; 8] = ["de", "es", "fr", "it", "pl", "ptbr", "ru", "uk"];

/// True if `target_lang` inflects second-person address / player-referring
/// words for grammatical gender.
pub fn is_gendered_target(target_lang: &str) -> bool {
    GENDERED_TARGETS.contains(&target_lang)
}

/// Prompt line pinning the player's grammatical gender for player-referring
/// text. Returns "" when no gender is set, or when the target language does
/// not inflect for gender (en, ja, ko, zhhans) — where it would be a no-op.
pub fn player_gender_directive(target_lang: &str) -> String {
    let gender = get_player_gender();
    if !matches!(gender.as_str(), "male" | "female" | "neutral") {
        return String::new();
    }
    if !is_gendered_target(target_lang) {
        return String::new();
    }
    let tgt = lang_display(target_lang);
    if gender == "neutral" {
        format!(
            "Player gender: avoid constructions that force the player's gender. Where {tgt} \
             would otherwise require a masculine or feminine form for second-person address \
             (the «you» being spoken to) or for adjectives, participles or past-tense verbs \
             describing the player, prefer gender-neutral phrasing — reword so the line reads \
             correctly for a player of any gender. Do not add explicit gender pronouns."
        )
    } else {
        let word = if gender == "male" {
            "masculine"
        } else {
            "feminine"
        };
        format!(
            "Player gender: the player character being addressed (the «you» being spoken to) is \
             {gender}. Where {tgt} grammar requires a gender for second-person address, or for \
             adjectives, participles or past-tense verbs describing the player, use the {word} form \
             — consistently throughout. Express gender through inflection only; do not add explicit \
             pronouns or parenthetical dual-gender forms."
        )
    }
}

// ── source-language and pair notes ───────────────────────────────────────────

fn source_extra(source_lang: &str) -> &'static str {
    match source_lang {
        "ru" => {
            "Source text is Russian — produce natural target-language text, \
             not a transliteration."
        }
        _ => "",
    }
}

fn pair_extra(source_lang: &str, target_lang: &str) -> &'static str {
    match (source_lang, target_lang) {
        // Russian → Ukrainian: explicit Cyrillic letter-mapping rules.
        ("ru", "uk") => {
            "Convert Russian-specific letters: ы→и, э→е, ъ→(drop), \
             ё→йо at word start/after vowel or ьо after consonant."
        }
        _ => "",
    }
}

fn lang_examples(source_lang: &str, target_lang: &str) -> &'static str {
    match (source_lang, target_lang) {
        ("en", "uk") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → Я прямую до Нової Атлантиди на зустріч із Сарою.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [ЗБІЙ] Доступ заборонено. Вхід не дозволено.\n\
             Mining Equipment → Гірниче обладнання"
        }
        ("ru", "uk") => {
            "Склад оружия → Склад зброї\n\
             Тюремная база Спейсеров → Тюремна база Спейсерів\n\
             [Солгать] Я ничего не знаю. → [Збрехати] Я нічого не знаю.\n\
             Добыча ресурсов → Видобування ресурсів\n\
             Диалог сотрудников \"ТерраБрю\" → Діалоги працівників «ТерраБрю»\n\
             Диалог сотрудников \"Чанкса\" → Діалоги працівників «Чанкса»"
        }
        ("en", "de") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → Ich bin auf dem Weg nach Neu-Atlantis, um Sarah zu treffen.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [FEHLER] Zugriff verweigert. Eintritt nicht autorisiert.\n\
             Mining Equipment → Bergbauausrüstung"
        }
        ("en", "es") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → Me dirijo a Nueva Atlántida para reunirme con Sarah.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [FALLO] Acceso denegado. Entrada no autorizada.\n\
             Mining Equipment → Equipo minero"
        }
        ("en", "fr") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → Je me dirige vers la Nouvelle-Atlantide pour rencontrer Sarah.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [ÉCHEC] Accès refusé. Entrée non autorisée.\n\
             Mining Equipment → Équipement minier"
        }
        ("en", "it") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → Mi sto dirigendo a Nuova Atlantide per incontrare Sarah.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [ERRORE] Accesso negato. Ingresso non autorizzato.\n\
             Mining Equipment → Attrezzatura mineraria"
        }
        ("en", "ja") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → サラと会うためにニューアトランティスへ向かっています。\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [失敗] アクセス拒否。入場は許可されていません。\n\
             Mining Equipment → 採掘装備"
        }
        ("en", "ko") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → 사라를 만나러 뉴 애틀랜티스로 향하고 있습니다.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [실패] 접근이 거부되었습니다. 입장이 승인되지 않았습니다.\n\
             Mining Equipment → 채굴 장비"
        }
        ("en", "pl") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → Zmierzam do Nowej Atlantydy, aby spotkać się z Sarah.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [BŁĄD] Odmowa dostępu. Wejście nieautoryzowane.\n\
             Mining Equipment → Sprzęt górniczy"
        }
        ("en", "ptbr") => {
            "I'm heading to New Atlantis to meet with Sarah. \
             → Estou indo para Nova Atlântida encontrar Sarah.\n\
             [FAILED] Access denied. Entry unauthorized. \
             → [FALHA] Acesso negado. Entrada não autorizada.\n\
             Mining Equipment → Equipamento de mineração"
        }
        _ => "",
    }
}

// ── the universal rule block ─────────────────────────────────────────────────

const BRACKET_RULES: &str = "\
3. Square brackets [] — four categories:\n\
   a) TRANSLATE dialogue-choice and skill tokens (keep the brackets, translate the word inside): \
[Lie]→[Збрехати], [Flirt]→[Залицятися], [Persuade]→[Переконати], \
[Intimidation]→[Залякування], [Speech]→[Промова], [Commerce]→[Торгівля], \
[Diplomat]→[Дипломат], [Distraction]→[Відволікання], [Extortion]→[Вимагання], \
[Piracy]→[Піратство], [Romance]→[Романтика], [Lethal]→[Летально], \
[Friendship]→[Дружба], [Commitment]→[Відданість], [Evidence]→[Доказ], \
[Security]→[Безпека], [Engineering]→[Інженерія], [Soldier]→[Солдат], \
[Surveying]→[Дослідження], [Scavenging]→[Мародерство], \
[Xenobiologist]→[Ксенобіолог], [Industrialist]→[Промисловець], \
[Robotics]→[Роботехніка], [Cyberneticist]→[Кібернетик], \
[MedPack]→[Аптечка], [Chems]→[Стимулятори], [Syringe]→[Шприц], \
[Wave]→[Помах], [Strikers]→[Страйкери].\n\
   b) PRESERVE unchanged — input-binding tokens (map to keyboard/gamepad keys): \
[Attack], [AltAttack], [SecondaryAttack], [PrimaryAttack], [Jump], [Sprint], [Sneak], [Back], \
[Melee], [Hack], [Pick], [Repair], [Sort], [Left], [Right], [Up], [Down], [Forward], \
[Move], [Look], [Boosters], [Cruise], [Steady], \
[L3], [R3], [LShoulder], [RShoulder], [LTrigger], [RTrigger], [XButton], \
[LeftStick], [RightStick], [StrafeLeft], [StrafeRight], [TogglePOV], [ReadyWeapon], \
[QuickInventory], [SelectTarget], [NextTarget], [PrevTarget], [TakeOff], \
[Accept], [Activate], [Cancel], [Confirm], [Reject], [Submit], [Edit], [Exit], \
[Play], [Leave], [Add], [All], [Yes], [No], [Click], \
[DataMenu], [Monocle], [SHMonocle], [Crew], \
[VehicleAim], [VehicleBoost], [VehicleExit], [VehicleFireWeapon], [VehicleHorn], \
[VehicleVertBoost], [VehicleResetCamera], \
[ExecuteJump], [StarbornPower], [WeaponGroup1], [WeaponGroup2], [WeaponGroup3], \
[WeaponReadyReload], [Space], [Mouse2], \
[RepairShip], [ShipBuilder], [ShipTransaction], [FastTravelShip], [CargoHold], \
[ToggleTracking], [ToggleView], [TogglePrecise], [ChangeMode], \
[PlaceBeacon], [PlaceMarker], [RotateLock], [RotatePick], \
[QuickkeyDown], [Quickkey10], [StartWait], [ApplyCritical], \
and all similar single-action bindings.\n\
   c) PRESERVE unchanged — NPC name references and variable placeholders: \
[Andreja], [Vasco], [Hunter], [Sakharov], [Starborn], [Name].\n\
   d) TRANSLATE — ALL-CAPS status/document codes and sentence-case labels: \
[CANCELED], [CRITICAL], [DELETED], [DELIVERED], [EMPTIED], [OPTIMIZED], \
[PARTICULATES], [PINGED], [PING], [REDACTED], [VATS]; \
also: [Restored], [Decrypted], [Redacted], [Deleted], [Signed], \
[Optional], [Unfinished], [Temporary], [Unknown], [Maintenance], \
[Volcanic], [Forest], [Desert], [Albino], [Common].\n\
   e) TRANSLATE any bracket content that is multiple words or full sentences \
(publisher notes, editorial remarks, book summaries, narrative asides). \
Keep the opening [ and closing ] exactly as in the source; translate ALL \
text between them, preserving any paragraph breaks inside. \
Example: [The second part is over 700 pages long.]→\
[Друга частина має понад 700 сторінок.]\n\
4. Do NOT add quotes not present in the source.\n\
5. Preserve leading and trailing spaces exactly as in the source.\n\
6. Match source punctuation and capitalization exactly.\n\
7. Translate content inside parentheses () — do not leave it in the source language.";

// ── TranslationRequest ───────────────────────────────────────────────────────

/// One translation request: everything `to_system_prompt` needs.
#[derive(Debug, Clone, Default)]
pub struct TranslationRequest {
    pub source_lang: String,
    pub target_lang: String,
    /// AI-fix mode: proofreader persona, edits rather than retranslates.
    pub fix_translation: bool,
    /// The flawed translation text being corrected (Python stores it in
    /// `fix_translation` itself; split here so the flag and text are distinct).
    pub flawed_translation: String,
    /// QC retry hints for fix mode.
    pub retry_hint: String,
    /// Developer context note (NLDT) explaining variables/usage.
    pub context_note: String,
    /// Glossary lines ("source = target"), injected verbatim.
    pub glossary_snippet: String,
    /// Character-voice addendum (translator profiles).
    pub character_profile_addendum: String,
    /// The text being translated (user turn).
    pub original_text: String,
    /// Lore RAG snippets, injected in the user turn (keeps the system prompt
    /// cache-stable).
    pub lore_snippet: String,
}

impl TranslationRequest {
    /// Generate the user-turn prompt (mirrors `TranslationRequest.to_prompt`).
    ///
    /// TranslateGemma was fine-tuned on the English Anchor format
    /// `"To {Language}:\n{text}"` — the target language must be the full
    /// display name. In fix mode the reference material and output anchor go
    /// here; the issue list stays in the SYSTEM prompt so translation-tuned
    /// models never translate the instructions themselves.
    pub fn to_prompt(&self) -> String {
        let src_name = lang_display(&self.source_lang);
        let tgt_name = lang_display(&self.target_lang);
        let lore_prefix = if self.lore_snippet.is_empty() {
            String::new()
        } else {
            format!("Lore context: {}\n\n", self.lore_snippet)
        };

        if let Some(fix) = &self.fix_translation_text() {
            return format!(
                "{lore_prefix}Original ({src_name}):\n{content}\n\nFlawed {tgt_name} translation:\n{fix}\n\nCorrected {tgt_name} translation:",
                content = self.original_text
            );
        }

        // The retry hint is deliberately NOT in the user turn: an English hint
        // after "To {tgt}:" leaks into translation-tuned output. It lives in
        // the system prompt instead.
        format!(
            "To {tgt_name}:\n{lore_prefix}{content}",
            content = self.original_text
        )
    }

    /// The flawed translation when fix mode is on (`fix_translation` doubles as
    /// a flag and the text in Python; here it is the text itself).
    fn fix_translation_text(&self) -> Option<&str> {
        if self.fix_translation {
            Some(self.flawed_translation.as_str())
        } else {
            None
        }
    }
}

impl TranslationRequest {
    /// Build a language-pair-aware system prompt.
    ///
    /// Three layers: universal header + rules, target-language style rule,
    /// optional pair notes + examples. In fix mode a proofreader persona
    /// replaces the translator persona.
    pub fn to_system_prompt(&self) -> String {
        let src_name = lang_display(&self.source_lang);
        let tgt_name = lang_display(&self.target_lang);

        if self.fix_translation {
            let style_rule = effective_style_rule(&self.target_lang);
            let issues_block = if self.retry_hint.is_empty() {
                "General quality issues."
            } else {
                self.retry_hint.trim()
            };
            let mut fix_base = format!(
                "You are a professional Bethesda Starfield game localization proofreader.\n\
                 You will receive a {src_name} source string and a flawed {tgt_name} translation. \
                 Fix ONLY the specific issues listed below. \
                 Preserve every other part of the existing translation unchanged.\n\
                 Output ONLY the corrected {tgt_name} translation — no labels, no commentary.\n\n\
                 Rules:\n\
                 1. {style_rule}\n\
                 2. Preserve ALL formatting tokens unchanged: <Alias=…>, <font>, \
                 [[TK_…]], [[STRUCT_BREAK_SGL_N]], [[STRUCT_BREAK_DBL_N]], \
                 \\n, \\t, %s, %d, %f, %.1f, %.2f, %.3f, %g, %e, %i, %u, %x, %%, %1$s, %2$d, #IDs.\n\
                 3. Keep brackets [] exactly as in the source unless the issue specifically requires fixing them.\n\
                 4. Do NOT change any correctly translated parts — edit as little as possible.\n\
                 \nIssues to fix:\n{issues_block}\n"
            );
            if !self.glossary_snippet.is_empty() {
                fix_base.push_str("\nGlossary (use these exact translations):\n");
                fix_base.push_str(&self.glossary_snippet);
            }
            let gender = player_gender_directive(&self.target_lang);
            if !gender.is_empty() {
                fix_base.push_str(&crate::trf!("\n\n{gender}", gender = gender));
            }
            let dials_block = with_customizations(|c| build_dials_prompt(&c.dials));
            if !dials_block.is_empty() {
                fix_base.push_str(&crate::trf!("\n\n{dials_block}", dials_block = dials_block));
            }
            let addendum = with_customizations(|c| c.addendum.clone());
            if !addendum.is_empty() {
                fix_base.push_str(&crate::trf!("\n\n{addendum}", addendum = addendum));
            }
            return fix_base;
        }

        let style_rule = effective_style_rule(&self.target_lang);

        let mut base = format!(
            "You are a professional Bethesda Starfield game localization translator.\n\
             Translate the {src_name} text to natural, polished {tgt_name}. \
             Output ONLY the translated text — no preamble, no notes, no commentary.\n\n\
             Rules:\n\
             1. {style_rule}\n\
             2. Preserve ALL formatting tokens unchanged: <Alias=…>, <font>, \
             [[TK_…]], [[STRUCT_BREAK_SGL_N]], [[STRUCT_BREAK_DBL_N]], \
             \\n, \\t, %s, %d, %f, %.1f, %.2f, %.3f, %g, %e, %i, %u, %x, %%, %1$s, %2$d, #IDs. \
             When [[STRUCT_BREAK_SGL_N]] or [[STRUCT_BREAK_DBL_N]] appears in the input, \
             output it verbatim at the same position — never convert it to \\n, \\н, or any other form. \
             Never alter, split, or translate these.\n\
             {BRACKET_RULES}"
        );

        // Source-language note (e.g. Russian needs a "don't transliterate" reminder).
        let src_extra = source_extra(&self.source_lang);
        let pair_extra = pair_extra(&self.source_lang, &self.target_lang);
        let note = [src_extra, pair_extra]
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        if !note.is_empty() {
            base.push_str(&crate::trf!("\nNote: {note}\n", note = note));
        }

        // Player-gender directive — only for gendered targets when set.
        let gender_directive = player_gender_directive(&self.target_lang);
        if !gender_directive.is_empty() {
            base.push_str(&crate::trf!("\n{gender_directive}\n", gender_directive = gender_directive));
        }

        let examples = lang_examples(&self.source_lang, &self.target_lang);
        if !examples.is_empty() {
            base.push_str(&format!("\nExamples:\n{examples}"));
        }

        if !self.context_note.is_empty() {
            base.push_str(&format!(
                "\nDeveloper context note (explains variables/usage): {}",
                self.context_note
            ));
        }
        if !self.glossary_snippet.is_empty() {
            base.push_str("\nGlossary (use these exact translations):\n");
            base.push_str(&self.glossary_snippet);
        }
        if !self.retry_hint.is_empty() {
            base.push_str(&self.retry_hint);
        }
        if !self.character_profile_addendum.is_empty() {
            base.push_str(&format!(
                "\n\n## Character Voice\n{}",
                self.character_profile_addendum
            ));
        }
        let dials_block = with_customizations(|c| build_dials_prompt(&c.dials));
        if !dials_block.is_empty() {
            base.push_str(&crate::trf!("\n\n{dials_block}", dials_block = dials_block));
        }
        let addendum = with_customizations(|c| c.addendum.clone());
        if !addendum.is_empty() {
            base.push_str(&crate::trf!("\n\n{addendum}", addendum = addendum));
        }
        base
    }
}
