//! Dialogue tree: hand-built plugin bytes with QUST/DIAL/INFO, topic-children
//! GRUP linkage, PNAM chain ordering, compressed records and localized stubs.

use bs_core::dialogue_tree::*;

fn header(flags: u32, tes4_data: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(b"TES4");
    data.extend_from_slice(&(tes4_data.len() as u32).to_le_bytes());
    data.extend_from_slice(&flags.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(tes4_data);
    data
}

fn field(sig: &str, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(sig.as_bytes());
    f.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    f.extend_from_slice(payload);
    f
}

fn record(sig: &str, form_id: u32, fields: &[u8]) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend_from_slice(sig.as_bytes());
    r.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    r.extend_from_slice(&0u32.to_le_bytes());
    r.extend_from_slice(&form_id.to_le_bytes());
    r.extend_from_slice(&0u16.to_le_bytes());
    r.extend_from_slice(&0u16.to_le_bytes());
    r.extend_from_slice(&0u16.to_le_bytes());
    r.extend_from_slice(&0u16.to_le_bytes());
    r.extend_from_slice(fields);
    r
}

fn grup(grup_type: u32, label: u32, body: &[u8]) -> Vec<u8> {
    let mut g = Vec::new();
    g.extend_from_slice(b"GRUP");
    g.extend_from_slice(&((24 + body.len()) as u32).to_le_bytes());
    g.extend_from_slice(&label.to_le_bytes());
    g.extend_from_slice(&grup_type.to_le_bytes());
    g.extend_from_slice(&0u32.to_le_bytes());
    g.extend_from_slice(&0u32.to_le_bytes());
    g.extend_from_slice(body);
    g
}

const GRUP_TOP: u32 = 0;
const GRUP_TOPIC_CHILDREN: u32 = 7;

fn plugin() -> Vec<u8> {
    let quest = record(
        "QUST",
        0x0000_0100,
        &{
            let mut f = field("EDID", b"MQ01_Side\0");
            f.extend_from_slice(&field("FULL", b"The Long Quest\0"));
            f
        },
    );
    let topic = record(
        "DIAL",
        0x0000_0200,
        &{
            let mut f = field("EDID", b"MQ01_Hello\0");
            f.extend_from_slice(&field("FULL", b"Greetings\0"));
            f.extend_from_slice(&field("QNAM", &0x0000_0100u32.to_le_bytes()));
            f
        },
    );
    let orphan = record(
        "DIAL",
        0x0000_0201,
        &{
            let mut f = field("EDID", b"Misc_Chat\0");
            f.extend_from_slice(&field("QNAM", &0x0000_0999u32.to_le_bytes()));
            f
        },
    );
    // responses: 0x301's predecessor is 0x300 → chain root 0x300 then 0x301
    let resp_root = record(
        "INFO",
        0x0000_0300,
        &{
            let mut f = field("NAM1", b"Welcome aboard, traveler.\0");
            f.extend_from_slice(&field("RNAM", b"Tell me about this place.\0"));
            f
        },
    );
    let resp_next = record(
        "INFO",
        0x0000_0301,
        &{
            let mut f = field("NAM1", b"Ask me anything.");
            f.extend_from_slice(&field("PNAM", &0x0000_0300u32.to_le_bytes()));
            f
        },
    );
    let resp_branch = record(
        "INFO",
        0x0000_0302,
        &{
            let mut f = field("NAM1", b"I already know.");
            f.extend_from_slice(&field("PNAM", &0x0000_0300u32.to_le_bytes()));
            f
        },
    );
    let mut children = Vec::new();
    children.extend(resp_root);
    children.extend(resp_next);
    children.extend(resp_branch);

    let mut data = header(0x0001, b"");
    data.extend(grup(GRUP_TOP, 0, &quest));
    data.extend(grup(GRUP_TOP, 0, &topic));
    data.extend(grup(GRUP_TOP, 0, &orphan));
    data.extend(grup(GRUP_TOPIC_CHILDREN, 0x0000_0200, &children));
    data
}

#[test]
fn quests_topics_and_responses_are_linked() {
    let tree = build_dialogue_tree_bytes(&plugin(), "utf-8").unwrap();
    assert_eq!(tree.quests.len(), 1);
    let quest = tree.quests.get(&0x100).unwrap();
    assert_eq!(quest.name, "The Long Quest");

    assert_eq!(tree.topics.len(), 2);
    let topic = tree.topics.get(&0x200).unwrap();
    assert_eq!(topic.name, "Greetings");
    assert_eq!(topic.quest_form_id, 0x100);
    assert!(tree.quest_topics(0x100).iter().any(|t| t.form_id == 0x200));

    // the misc topic's QNAM points nowhere → orphan
    let orphans = tree.orphan_topics();
    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].form_id, 0x201);
}

#[test]
fn responses_follow_the_pnam_chain_and_branches_start_new_roots() {
    let tree = build_dialogue_tree_bytes(&plugin(), "utf-8").unwrap();
    let list = tree.topic_response_list(0x200);
    let ids: Vec<u32> = list.iter().map(|r| r.form_id).collect();
    // root first, its chain successor next, then the branch as a new root
    assert_eq!(ids, vec![0x300, 0x301, 0x302]);
    let root = tree.responses.get(&0x300).unwrap();
    assert_eq!(root.npc_line, "Welcome aboard, traveler.");
    assert_eq!(root.player_prompt, "Tell me about this place.");
    assert_eq!(root.topic_form_id, 0x200, "from the containing topic-children GRUP");
    assert_eq!(tree.responses.get(&0x301).unwrap().prev_form_id, 0x300);
}

#[test]
fn localized_plugins_show_string_id_placeholders() {
    let mut data = header(0x0081, b"");
    let topic = record(
        "DIAL",
        0x0000_0200,
        &{
            let mut f = field("EDID", b"T\0");
            f.extend_from_slice(&field("FULL", &0x0000_1234u32.to_le_bytes()));
            f
        },
    );
    data.extend(grup(GRUP_TOP, 0, &topic));
    let tree = build_dialogue_tree_bytes(&data, "utf-8").unwrap();
    assert_eq!(tree.topics.get(&0x200).unwrap().name, "[StringID:00001234]");
}

#[test]
fn compressed_records_are_parsed() {
    use std::io::Write;
    let topic = record("DIAL", 0x0000_0200, &{
        let mut f = field("EDID", b"Comp\0");
        f.extend_from_slice(&field("FULL", b"Compressed Topic\0"));
        f
    });
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&topic[24..]).unwrap();
    let compressed_body = encoder.finish().unwrap();

    // record with the compressed flag and a 4-byte uncompressed size prefix
    let mut rec = Vec::new();
    rec.extend_from_slice(b"DIAL");
    rec.extend_from_slice(&((4 + compressed_body.len()) as u32).to_le_bytes());
    rec.extend_from_slice(&0x0004_0000u32.to_le_bytes());
    rec.extend_from_slice(&0x0000_0200u32.to_le_bytes());
    rec.extend_from_slice(&0u16.to_le_bytes());
    rec.extend_from_slice(&0u16.to_le_bytes());
    rec.extend_from_slice(&0u16.to_le_bytes());
    rec.extend_from_slice(&0u16.to_le_bytes());
    rec.extend_from_slice(&(compressed_body.len() as u32).to_le_bytes());
    rec.extend_from_slice(&compressed_body);

    let data = header(0x0001, b"");
    let mut data = data;
    data.extend(grup(GRUP_TOP, 0, &rec));
    let tree = build_dialogue_tree_bytes(&data, "utf-8").unwrap();
    assert_eq!(tree.topics.get(&0x200).unwrap().name, "Compressed Topic");
}

#[test]
fn not_a_plugin_is_an_error() {
    assert!(build_dialogue_tree_bytes(b"junk", "utf-8").is_err());
}
