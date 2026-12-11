//! Port of `tests/test_ko_particle_checker.py` — Hangul arithmetic, particle
//! pair selection, and both checks (pure; the word list is a stub).

use bs_gui::ko_particles::{
    check_batchim_particles, check_particles, check_placeholder_particles, fix_particles,
    has_batchim, has_rieul_batchim, is_hangul_syllable, jongseong_index, BATCHIM_PAIRS,
    CONJUNCTION, INSTRUMENTAL, OBJECT, PARTICLE_PAIRS, SUBJECT, TOPIC,
};

/// A stub dictionary covering exactly the nouns/verbs the tests need, so the
/// real 2016 frequency list is never read.
fn stub_word(token: &str) -> Option<bool> {
    const WORDS: &[&str] = &[
        // nouns the stems resolve to
        "사람",
        "함선",
        "바다",
        "우주",
        "가을",
        "효과",
        "모험가",
        "반응로",
        "항목",
        "자세",
        "하늘",
        // words that must NOT be split into stem+particle
        "없는",
        "안는",
        "먹는",
    ];
    Some(WORDS.contains(&token))
}

// ── Hangul syllable arithmetic ──────────────────────────────────────────────

#[test]
fn hangul_syllable_detection() {
    assert!(is_hangul_syllable('가'));
    assert!(is_hangul_syllable('힣'));
    assert!(!is_hangul_syllable('A'));
    assert!(
        !is_hangul_syllable('ㄱ'),
        "a bare jamo is not a syllable block"
    );
}

#[test]
fn jongseong_indices() {
    for (syllable, expected) in [
        ('가', 0),
        ('각', 1),
        ('갈', 8),
        ('감', 16),
        ('강', 21),
        ('삼', 16),
        ('투', 0),
        ('리', 0),
    ] {
        assert_eq!(jongseong_index(syllable), Some(expected), "{syllable}");
    }
    assert_eq!(jongseong_index('x'), None);
}

#[test]
fn batchim_detection() {
    assert!(has_batchim('람') && has_batchim('선') && has_batchim('삼'));
    assert!(!has_batchim('다') && !has_batchim('투') && !has_batchim('리'));
}

#[test]
fn rieul_batchim_detection() {
    assert!(has_rieul_batchim('울') && has_rieul_batchim('갈'));
    assert!(!has_rieul_batchim('각') && !has_rieul_batchim('가'));
}

// ── Particle pair selection ─────────────────────────────────────────────────

#[test]
fn expected_after_consonant_and_vowel() {
    assert_eq!(TOPIC.expected_after('람'), "은");
    assert_eq!(TOPIC.expected_after('나'), "는");
    assert_eq!(SUBJECT.expected_after('람'), "이");
    assert_eq!(SUBJECT.expected_after('나'), "가");
    assert_eq!(OBJECT.expected_after('람'), "을");
    assert_eq!(OBJECT.expected_after('나'), "를");
    assert_eq!(CONJUNCTION.expected_after('람'), "과");
    assert_eq!(CONJUNCTION.expected_after('나'), "와");
}

#[test]
fn instrumental_rieul_exception() {
    assert_eq!(INSTRUMENTAL.expected_after('울'), "로", "서울로");
    assert_eq!(INSTRUMENTAL.expected_after('각'), "으로");
    assert_eq!(INSTRUMENTAL.expected_after('가'), "로");
}

#[test]
fn the_wrong_fork_h3_example() {
    // 쓰리 ends in 리 — a vowel. Read as 에이치삼 the final 삼 carries a ㅁ
    // 받침, the only reading under which H3 takes 은/을/이.
    assert!(!has_batchim('리'));
    assert_eq!(TOPIC.expected_after('리'), "는");
    assert!(has_batchim('삼'));
    assert_eq!(TOPIC.expected_after('삼'), "은");
}

#[test]
fn only_topic_and_object_are_stem_checked() {
    assert_eq!(BATCHIM_PAIRS.len(), 2);
    assert_eq!(BATCHIM_PAIRS[0].role, TOPIC.role);
    assert_eq!(BATCHIM_PAIRS[1].role, OBJECT.role);
    assert_eq!(PARTICLE_PAIRS.len(), 5);
}

// ── Placeholder check (sound, no dictionary) ────────────────────────────────

#[test]
fn placeholder_particles_flagged() {
    for (text, expected) in [
        ("<Alias=Player>은 죽었습니다.", "은(는)"),
        ("<Alias=Player>는 죽었습니다.", "은(는)"),
        ("%s이 도착했습니다.", "이(가)"),
        ("%s를 찾았습니다.", "을(를)"),
        ("<mag>을 회복합니다.", "을(를)"),
        ("{name}와 함께", "와(과)"),
        ("{path}로 내보냄", "(으)로"),
        ("{path}으로 내보냄", "(으)로"),
        ("<0.Name>이 필요합니다.", "이(가)"),
    ] {
        let issues = check_placeholder_particles(text);
        assert_eq!(issues.len(), 1, "{text}: {issues:?}");
        assert_eq!(issues[0].kind, "placeholder", "{text}");
        assert_eq!(issues[0].expected, expected, "{text}");
    }
}

#[test]
fn placeholder_particles_not_flagged() {
    for text in [
        "<Alias=Player>은(는) 죽었습니다.", // already both-form
        "%s이(가) 도착했습니다.",
        "{path}(으)로 내보냄",
        "<Alias=X>은행에 갔다",   // 은행 = bank; 은 heads the next word
        "{count}개 항목",         // 개 is not a particle
        "<b>사라</b>는 떠났다",   // formatting tag: the noun is known
        "우주선이 도착했습니다.", // no placeholder at all
    ] {
        assert!(
            check_placeholder_particles(text).is_empty(),
            "{text}: {:?}",
            check_placeholder_particles(text)
        );
    }
}

#[test]
fn placeholder_check_needs_no_word_list() {
    // The placeholder check never consults the dictionary by construction.
    assert_eq!(check_placeholder_particles("%s를 찾았습니다.").len(), 1);
}

#[test]
fn multiple_placeholders_all_reported() {
    let issues = check_placeholder_particles("<Alias=A>은 %s를 봤다");
    let expected: Vec<&str> = issues.iter().map(|i| i.expected.as_str()).collect();
    assert_eq!(expected, ["은(는)", "을(를)"]);
}

// ── Batchim check (precision-first) ─────────────────────────────────────────

#[test]
fn batchim_mismatch_flagged() {
    for (text, context, found, expected) in [
        ("사람는 죽었다", "사람", "는", "은"),   // ㅁ 받침 → 은
        ("함선를 수리했다", "함선", "를", "을"), // ㄴ 받침 → 을
        ("바다은 넓다", "바다", "은", "는"),     // vowel-final → 는
    ] {
        let issues = check_batchim_particles(text, Some(stub_word));
        assert_eq!(issues.len(), 1, "{text}: {issues:?}");
        assert_eq!(issues[0].context, context, "{text}");
        assert_eq!(issues[0].found, found, "{text}");
        assert_eq!(issues[0].expected, expected, "{text}");
    }
}

#[test]
fn batchim_not_flagged() {
    for (text, why) in [
        ("우주는 넓다", "우주 is vowel-final; 는 is correct"),
        ("함선을 수리했다", "함선 has a ㄴ 받침; 을 is correct"),
        ("없는 항목", "adnominal verb ending; 없는 is itself a word"),
        ("안는 자세", "안 is a one-syllable verb stem"),
        ("먹는 것", "adnominal verb ending"),
        ("가을 하늘", "가을 = autumn, a word, not 가 + 을"),
        (
            "모험가 등록",
            "가 is the Sino-Korean -家 suffix; 이/가 excluded",
        ),
        (
            "반응로 동력",
            "로 is the Sino-Korean -爐 suffix; (으)로 excluded",
        ),
        (
            "효과 없음",
            "과 is the Sino-Korean -果 suffix; 과/와 excluded",
        ),
    ] {
        let issues = check_batchim_particles(text, Some(stub_word));
        assert!(issues.is_empty(), "{text} ({why}): {issues:?}");
    }
}

#[test]
fn batchim_check_is_silent_without_word_list() {
    assert!(check_batchim_particles("사람는 죽었다", None).is_empty());
}

// ── Combined + autofix ──────────────────────────────────────────────────────

#[test]
fn check_particles_orders_by_position() {
    let issues = check_particles("사람는 %s를 봤다", Some(stub_word));
    let kinds: Vec<&str> = issues.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, ["batchim", "placeholder"]);
    assert!(issues[0].start < issues[1].start);
}

#[test]
fn fix_particles_rewrites_both_kinds() {
    let (fixed, messages) = fix_particles("사람는 %s를 봤다", Some(stub_word));
    assert_eq!(fixed, "사람은 %s을(를) 봤다");
    assert_eq!(messages, ["사람는 → 사람은", "%s를 → %s을(를)"]);
}

#[test]
fn fix_particles_is_idempotent() {
    let (once, _) = fix_particles("<Alias=Player>은 죽었습니다.", Some(stub_word));
    assert_eq!(once, "<Alias=Player>은(는) 죽었습니다.");
    let (twice, messages) = fix_particles(&once, Some(stub_word));
    assert_eq!(twice, once);
    assert!(messages.is_empty());
}

#[test]
fn fix_particles_noop_on_clean_text() {
    let text = "우주선이 도착했습니다.";
    let (fixed, messages) = fix_particles(text, Some(stub_word));
    assert_eq!(fixed, text);
    assert!(messages.is_empty());
}
