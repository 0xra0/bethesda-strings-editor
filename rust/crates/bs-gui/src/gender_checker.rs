//! Port of `gui/gender_checker.py` — Ukrainian gendered noun–adjective
//! agreement.
//!
//! Works without a morphological library:
//! * adjective gender is inferred from nominative-case endings,
//! * noun gender is read from a curated dictionary of game-relevant nouns,
//!   keyed on the nominative singular form.
//!
//! Only tokens that exactly match the dictionary trigger a check, so inflected
//! forms are silently skipped — recall is traded for precision, because an
//! inaccurate report would be auto-fixed unattended.

/// masculine (чоловічий)
pub const M: &str = "M";
/// feminine (жіночий)
pub const F: &str = "F";
/// neuter (середній)
pub const N: &str = "N";

/// Full label for a gender code.
pub fn gender_label(code: &str) -> &'static str {
    match code {
        M => "чол. (M)",
        F => "жін. (F)",
        N => "сер. (N)",
        _ => "?",
    }
}

pub const NOUN_GENDER: &[(&str, &str)] = &[
    ("агент", "M"),
    ("акцент", "M"),
    ("аналіз", "M"),
    ("ангар", "M"),
    ("андроїд", "M"),
    ("аномалія", "F"),
    ("армія", "F"),
    ("артефакт", "M"),
    ("астронавт", "M"),
    ("атмосфера", "F"),
    ("база", "F"),
    ("баланс", "M"),
    ("безпека", "F"),
    ("битва", "F"),
    ("борт", "M"),
    ("бранець", "M"),
    ("броня", "F"),
    ("бюро", "N"),
    ("біженець", "M"),
    ("бій", "M"),
    ("вантаж", "M"),
    ("варта", "F"),
    ("вартість", "F"),
    ("вахта", "F"),
    ("версія", "F"),
    ("вибух", "M"),
    ("вид", "M"),
    ("виживання", "N"),
    ("вирок", "M"),
    ("вирішення", "N"),
    ("влада", "F"),
    ("воля", "F"),
    ("ворог", "M"),
    ("вплив", "M"),
    ("втрата", "F"),
    ("відео", "N"),
    ("відлуння", "N"),
    ("відлік", "M"),
    ("відновлення", "N"),
    ("відповідальність", "F"),
    ("відповідь", "F"),
    ("відпочинок", "M"),
    ("відстань", "F"),
    ("відсік", "M"),
    ("вікно", "N"),
    ("галактика", "F"),
    ("герой", "M"),
    ("гравітація", "F"),
    ("граната", "F"),
    ("датчик", "M"),
    ("двигун", "M"),
    ("джерело", "N"),
    ("добро", "N"),
    ("документ", "M"),
    ("допомога", "F"),
    ("дорога", "F"),
    ("дослідження", "N"),
    ("дослідник", "M"),
    ("доступ", "M"),
    ("думка", "F"),
    ("дівчина", "F"),
    ("елемент", "M"),
    ("ефект", "M"),
    ("жінка", "F"),
    ("забезпечення", "N"),
    ("завдання", "N"),
    ("завершення", "N"),
    ("загадка", "F"),
    ("загроза", "F"),
    ("загін", "M"),
    ("запит", "M"),
    ("захисник", "M"),
    ("захист", "M"),
    ("захід", "M"),
    ("збереження", "N"),
    ("зброя", "F"),
    ("зв'язок", "M"),
    ("звіт", "M"),
    ("здоров'я", "N"),
    ("зло", "N"),
    ("злодій", "M"),
    ("злочин", "M"),
    ("злочинець", "M"),
    ("знання", "N"),
    ("значення", "N"),
    ("зображення", "N"),
    ("зона", "F"),
    ("зразок", "M"),
    ("зустріч", "F"),
    ("зірка", "F"),
    ("канал", "M"),
    ("капітан", "M"),
    ("карта", "F"),
    ("клас", "M"),
    ("код", "M"),
    ("колонія", "F"),
    ("команда", "F"),
    ("командир", "M"),
    ("компроміс", "M"),
    ("контракт", "M"),
    ("контроль", "M"),
    ("конфлікт", "M"),
    ("корабель", "M"),
    ("корпорація", "F"),
    ("корпус", "M"),
    ("космонавт", "M"),
    ("кров", "F"),
    ("кімната", "F"),
    ("людина", "F"),
    ("людство", "N"),
    ("лікар", "M"),
    ("майбутнє", "N"),
    ("маневр", "M"),
    ("маршрут", "M"),
    ("маяк", "M"),
    ("мережа", "F"),
    ("мета", "F"),
    ("метод", "M"),
    ("механік", "M"),
    ("мешканець", "M"),
    ("минуле", "N"),
    ("мова", "F"),
    ("модуль", "M"),
    ("можливість", "F"),
    ("море", "N"),
    ("місце", "N"),
    ("місія", "F"),
    ("навчання", "N"),
    ("навігатор", "M"),
    ("нагорода", "F"),
    ("назва", "F"),
    ("найманець", "M"),
    ("наказ", "M"),
    ("наслідок", "M"),
    ("наука", "F"),
    ("небезпека", "F"),
    ("небо", "N"),
    ("новина", "F"),
    ("об'єкт", "M"),
    ("обладнання", "N"),
    ("обличчя", "N"),
    ("обмін", "M"),
    ("огляд", "M"),
    ("оператор", "M"),
    ("операція", "F"),
    ("орбіта", "F"),
    ("організація", "F"),
    ("особа", "F"),
    ("оточення", "N"),
    ("офіцер", "M"),
    ("охорона", "F"),
    ("охоронець", "M"),
    ("паливо", "N"),
    ("пам'ять", "F"),
    ("пароль", "M"),
    ("пасажир", "M"),
    ("патруль", "M"),
    ("перевага", "F"),
    ("перемога", "F"),
    ("переміщення", "N"),
    ("переселенець", "M"),
    ("питання", "N"),
    ("план", "M"),
    ("планета", "F"),
    ("платформа", "F"),
    ("повідомлення", "N"),
    ("позиція", "F"),
    ("покоління", "N"),
    ("покращення", "N"),
    ("поле", "N"),
    ("полонений", "M"),
    ("помилка", "F"),
    ("попередження", "N"),
    ("поразка", "F"),
    ("порт", "M"),
    ("портал", "M"),
    ("порятунок", "M"),
    ("постать", "F"),
    ("постріл", "M"),
    ("потік", "M"),
    ("право", "N"),
    ("прибуток", "M"),
    ("привід", "M"),
    ("призначення", "N"),
    ("прийом", "M"),
    ("природа", "F"),
    ("проблема", "F"),
    ("провал", "M"),
    ("прогрес", "M"),
    ("пропозиція", "F"),
    ("протокол", "M"),
    ("пункт", "M"),
    ("пустеля", "F"),
    ("підрозділ", "M"),
    ("підтвердження", "N"),
    ("пілот", "M"),
    ("радіо", "N"),
    ("ракета", "F"),
    ("рана", "F"),
    ("реактор", "M"),
    ("режим", "M"),
    ("результат", "M"),
    ("рейс", "M"),
    ("ресурс", "M"),
    ("ризик", "M"),
    ("робот", "M"),
    ("розвідка", "F"),
    ("розвідник", "M"),
    ("розклад", "M"),
    ("розмір", "M"),
    ("рух", "M"),
    ("рівень", "M"),
    ("рішення", "N"),
    ("сектор", "M"),
    ("сервер", "M"),
    ("середовище", "N"),
    ("серце", "N"),
    ("сигнал", "M"),
    ("сила", "F"),
    ("система", "F"),
    ("ситуація", "F"),
    ("сканер", "M"),
    ("слабкість", "F"),
    ("слово", "N"),
    ("солдат", "M"),
    ("сонце", "N"),
    ("союзник", "M"),
    ("список", "M"),
    ("спорядження", "N"),
    ("стан", "M"),
    ("станція", "F"),
    ("стежка", "F"),
    ("стратегія", "F"),
    ("структура", "F"),
    ("тактика", "F"),
    ("таємниця", "F"),
    ("теорія", "F"),
    ("теперішнє", "N"),
    ("термінал", "M"),
    ("технологія", "F"),
    ("тип", "M"),
    ("торговець", "M"),
    ("торпеда", "F"),
    ("точка", "F"),
    ("транспорт", "M"),
    ("тривога", "F"),
    ("тіло", "N"),
    ("увага", "F"),
    ("удар", "M"),
    ("управління", "N"),
    ("успіх", "M"),
    ("флот", "M"),
    ("форма", "F"),
    ("фракція", "F"),
    ("ціль", "F"),
    ("ціна", "F"),
    ("частота", "F"),
    ("черга", "F"),
    ("число", "N"),
    ("швидкість", "F"),
    ("шлюз", "M"),
    ("шпигун", "M"),
    ("штурм", "M"),
    ("якість", "F"),
    ("ідея", "F"),
    ("ім'я", "N"),
    ("інженер", "M"),
    ("інформація", "F"),
    ("інцидент", "M"),
    ("існування", "N"),
];

pub const DETERMINER_GENDER: &[(&str, &str)] = &[
    ("важлива", "F"),
    ("важливе", "N"),
    ("важливий", "M"),
    ("ваш", "M"),
    ("ваша", "F"),
    ("ваше", "N"),
    ("велика", "F"),
    ("велике", "N"),
    ("великий", "M"),
    ("весь", "M"),
    ("все", "N"),
    ("вся", "F"),
    ("головна", "F"),
    ("головне", "N"),
    ("головний", "M"),
    ("друга", "F"),
    ("друге", "N"),
    ("другий", "M"),
    ("жодна", "F"),
    ("жодне", "N"),
    ("жодний", "M"),
    ("кожен", "M"),
    ("кожна", "F"),
    ("кожне", "N"),
    ("кожний", "M"),
    ("мала", "F"),
    ("мале", "N"),
    ("малий", "M"),
    ("моя", "F"),
    ("моє", "N"),
    ("мій", "M"),
    ("наступна", "F"),
    ("наступне", "N"),
    ("наступний", "M"),
    ("наш", "M"),
    ("наша", "F"),
    ("наше", "N"),
    ("нова", "F"),
    ("нове", "N"),
    ("новий", "M"),
    ("один", "M"),
    ("одна", "F"),
    ("одне", "N"),
    ("остання", "F"),
    ("останнє", "N"),
    ("останній", "M"),
    ("ота", "F"),
    ("оте", "N"),
    ("отой", "M"),
    ("оце", "N"),
    ("оцей", "M"),
    ("оця", "F"),
    ("п'ята", "F"),
    ("п'яте", "N"),
    ("п'ятий", "M"),
    ("перша", "F"),
    ("перше", "N"),
    ("перший", "M"),
    ("погана", "F"),
    ("погане", "N"),
    ("поганий", "M"),
    ("сам", "M"),
    ("сама", "F"),
    ("саме", "N"),
    ("стара", "F"),
    ("старе", "N"),
    ("старий", "M"),
    ("та", "F"),
    ("така", "F"),
    ("таке", "N"),
    ("такий", "M"),
    ("твоя", "F"),
    ("твоє", "N"),
    ("твій", "M"),
    ("те", "N"),
    ("той", "M"),
    ("третя", "F"),
    ("третє", "N"),
    ("третій", "M"),
    ("увесь", "M"),
    ("усе", "N"),
    ("уся", "F"),
    ("хороша", "F"),
    ("хороше", "N"),
    ("хороший", "M"),
    ("це", "N"),
    ("цей", "M"),
    ("ця", "F"),
    ("четверта", "F"),
    ("четверте", "N"),
    ("четвертий", "M"),
    ("чий", "M"),
    ("чия", "F"),
    ("чиє", "N"),
    ("яка", "F"),
    ("яке", "N"),
    ("який", "M"),
    ("інша", "F"),
    ("інше", "N"),
    ("інший", "M"),
];

pub const NON_ADJ_IY: &[&str] = &[
    "бій",
    "геній",
    "змій",
    "матеріал",
    "настрій",
    "рій",
    "сценарій",
];

pub const NEUT_NOUN_E: &[&str] = &[
    "вікно",
    "добро",
    "зло",
    "море",
    "місце",
    "небо",
    "поле",
    "серце",
    "слово",
    "сонце",
    "тіло",
];

// ── Type: a mismatch ──────────────────────────────────────────────────────────

/// One adjective/noun gender disagreement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenderMismatch {
    pub row_index: usize,
    pub string_id: u32,
    /// full translated string
    pub text: String,
    /// the adjective/determiner found
    pub adj_token: String,
    /// the noun found
    pub noun_token: String,
    pub adj_gender: String,
    pub noun_gender: String,
    /// word position of the adjective in the token list
    pub adj_pos: usize,
    /// "adj→noun" or "noun←adj"
    pub pattern: String,
}

impl GenderMismatch {
    /// Short context snippet around the mismatch.
    pub fn context(&self) -> String {
        let text_lower = self.text.to_lowercase();
        let adj_lower = self.adj_token.to_lowercase();
        // `find` returns a *byte* offset; convert it to a char index before
        // slicing, or every Cyrillic context (2 bytes per char) is misplaced.
        let Some(byte_idx) = text_lower.find(&adj_lower) else {
            return self.text.chars().take(120).collect();
        };
        let idx = self.text[..byte_idx.min(self.text.len())].chars().count();
        let chars: Vec<char> = self.text.chars().collect();
        let start = idx.saturating_sub(20);
        let end = (idx + self.adj_token.chars().count() + 40).min(chars.len());
        let mut snippet: String = chars[start..end].iter().collect();
        if start > 0 {
            snippet.insert(0, '…');
        }
        if end < chars.len() {
            snippet.push('…');
        }
        snippet
    }

    pub fn message(&self) -> String {
        format!(
            "Adjective \"{}\" ({}) disagrees with noun \"{}\" ({})",
            self.adj_token,
            gender_label(&self.adj_gender),
            self.noun_token,
            gender_label(&self.noun_gender)
        )
    }
}

// ── Word-list hook ────────────────────────────────────────────────────────────

/// Look up whether a word is in the Ukrainian word list. `None` = unavailable.
pub type UkWordFn = fn(&str) -> Option<bool>;

/// True if `word_lower` (ending in `-е`/`-є`) is a neuter adjective.
///
/// Strips the terminal vowel and checks whether stem + `-ий`/`-ій` is a real
/// word: this rejects verbs (`переможе` → `переможий` ✗) while accepting
/// adjectives (`свіже` → `свіжий` ✓). A missing word list means "not an
/// adjective" rather than a guess.
pub fn is_neut_adj(word_lower: &str, word_list: Option<UkWordFn>) -> bool {
    if NEUT_NOUN_E.contains(&word_lower) {
        return false;
    }
    let mut chars: Vec<char> = word_lower.chars().collect();
    if chars.is_empty() {
        return false;
    }
    chars.pop();
    let stem: String = chars.into_iter().collect();
    if stem.is_empty() {
        return false;
    }
    let Some(is_word) = word_list else {
        return false;
    };
    is_word(&format!("{stem}ий")).unwrap_or(false) || is_word(&format!("{stem}ій")).unwrap_or(false)
}

/// The gender an adjective/determiner's nominative ending suggests.
pub fn adj_gender(token: &str, word_list: Option<UkWordFn>) -> Option<String> {
    let w = token.to_lowercase();
    let len = w.chars().count();

    // 1. Exact determiner / possessive lookup.
    if let Some((_, g)) = DETERMINER_GENDER.iter().find(|(k, _)| *k == w) {
        return Some((*g).to_string());
    }

    // 2. Masculine adjective: -ий or -ій (not a known noun).
    if len >= 4 && (w.ends_with("ий") || w.ends_with("ій")) && !NON_ADJ_IY.contains(&w.as_str())
    {
        return Some(M.to_string());
    }

    // 3. Neuter adjective: -е or -є, validated by the stem check.
    if len >= 4 && (w.ends_with('е') || w.ends_with('є')) && is_neut_adj(&w, word_list) {
        return Some(N.to_string());
    }

    // Feminine adjectives are deliberately not guessed from the -а/-я ending:
    // too many nouns share it, and the determiner table covers the common forms.
    None
}

/// Is `token` itself a Cyrillic word (the tokeniser's notion)?
fn is_cyrillic_word_char(c: char) -> bool {
    matches!(c,
        'а'..='я' | 'А'..='Я' | 'і' | 'І' | 'ї' | 'Ї' | 'є' | 'Є' | 'ґ' | 'Ґ'
        | '\'' | 'ʼ' | '’')
}

/// Split a string into Cyrillic word tokens.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if is_cyrillic_word_char(ch) {
            current.push(ch);
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// The noun's gender from the curated dictionary, if the token is an exact match.
pub fn noun_gender(token: &str) -> Option<&'static str> {
    let lower = token.to_lowercase();
    NOUN_GENDER
        .iter()
        .find(|(k, _)| *k == lower)
        .map(|(_, g)| *g)
}

/// Scan `(id, translated)` rows for adjective/noun gender mismatches.
///
/// Only exact nominative-singular dictionary nouns are tested; inflected forms
/// are skipped to keep the false-positive rate at zero.
pub fn check_gender_agreement(
    rows: &[(u32, String)],
    word_list: Option<UkWordFn>,
) -> Vec<GenderMismatch> {
    let mut results: Vec<GenderMismatch> = Vec::new();

    for (row_index, (string_id, translated)) in rows.iter().enumerate() {
        let translated = translated.trim();
        if translated.is_empty() {
            continue;
        }
        let tokens = tokenize(translated);
        let mut seen: Vec<(usize, &'static str)> = Vec::new();

        for (j, tok) in tokens.iter().enumerate() {
            let Some(noun_g) = noun_gender(tok) else {
                continue;
            };

            // Pattern A: the preceding token is an adjective.
            if j > 0 {
                if let Some(adj_g) = adj_gender(&tokens[j - 1], word_list) {
                    if adj_g != noun_g && !seen.contains(&(j - 1, "A")) {
                        seen.push((j - 1, "A"));
                        results.push(GenderMismatch {
                            row_index,
                            string_id: *string_id,
                            text: translated.to_string(),
                            adj_token: tokens[j - 1].clone(),
                            noun_token: tok.clone(),
                            adj_gender: adj_g,
                            noun_gender: noun_g.to_string(),
                            adj_pos: j - 1,
                            pattern: "adj→noun".into(),
                        });
                    }
                }
            }

            // Pattern B: the following token is a predicative adjective.
            if j + 1 < tokens.len() {
                if let Some(adj_g) = adj_gender(&tokens[j + 1], word_list) {
                    if adj_g != noun_g && !seen.contains(&(j + 1, "B")) {
                        seen.push((j + 1, "B"));
                        results.push(GenderMismatch {
                            row_index,
                            string_id: *string_id,
                            text: translated.to_string(),
                            adj_token: tokens[j + 1].clone(),
                            noun_token: tok.clone(),
                            adj_gender: adj_g,
                            noun_gender: noun_g.to_string(),
                            adj_pos: j + 1,
                            pattern: "noun←adj".into(),
                        });
                    }
                }
            }
        }
    }
    results
}
