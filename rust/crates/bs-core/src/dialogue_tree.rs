//! Port of `bethesda_strings/dialogue_tree.py` — the Quest → Topic → Response
//! hierarchy read straight out of a plugin's records.
//!
//! `QUST` gives quests, `DIAL` topics (linked to their quest by `QNAM`), and
//! `INFO` responses (`NAM1` what the NPC says, `RNAM` the player's choice
//! prompt, `PNAM` the predecessor response). Responses are grouped under their
//! parent `DIAL` via the containing topic-children GRUP and ordered along the
//! `PNAM` chain, roots first.
//!
//! This is read-only structure for translation context — the editor never
//! writes it back.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

const FLAG_LOCALIZED: u32 = 0x0000_0080;
const FLAG_COMPRESSED: u32 = 0x0004_0000;
/// GRUP type whose label is the parent topic's FormID.
const GRUP_TOPIC_CHILDREN: u32 = 7;

#[derive(Debug, Clone, Serialize)]
pub struct QuestNode {
    pub form_id: u32,
    pub edid: String,
    /// `FULL` display name, or the EDID fallback
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopicNode {
    pub form_id: u32,
    pub edid: String,
    pub name: String,
    /// `QNAM` field — 0 if unlinked
    pub quest_form_id: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResponseNode {
    pub form_id: u32,
    pub edid: String,
    /// `NAM1` — what the NPC says
    pub npc_line: String,
    /// `RNAM` — what the player sees in the choice menu
    pub player_prompt: String,
    /// `PNAM` — predecessor response FormID (0 = chain root)
    pub prev_form_id: u32,
    /// parent DIAL FormID (from the containing topic-children GRUP)
    pub topic_form_id: u32,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DialogueTree {
    pub quests: BTreeMap<u32, QuestNode>,
    pub topics: BTreeMap<u32, TopicNode>,
    pub responses: BTreeMap<u32, ResponseNode>,
    /// topic FormID → its responses in `PNAM`-chain order
    pub topic_responses: BTreeMap<u32, Vec<u32>>,
}

impl DialogueTree {
    /// Topics whose `QNAM` does not reference a known `QUST`.
    pub fn orphan_topics(&self) -> Vec<&TopicNode> {
        let mut orphans: Vec<&TopicNode> = self
            .topics
            .values()
            .filter(|t| !self.quests.contains_key(&t.quest_form_id))
            .collect();
        orphans.sort_by(|a, b| a.name.cmp(&b.name));
        orphans
    }

    pub fn quest_topics(&self, quest_form_id: u32) -> Vec<&TopicNode> {
        let mut topics: Vec<&TopicNode> = self
            .topics
            .values()
            .filter(|t| t.quest_form_id == quest_form_id)
            .collect();
        topics.sort_by(|a, b| a.name.cmp(&b.name));
        topics
    }

    pub fn topic_response_list(&self, topic_form_id: u32) -> Vec<&ResponseNode> {
        self.topic_responses
            .get(&topic_form_id)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| self.responses.get(id))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Parse a plugin file and return the dialogue tree structure.
pub fn build_dialogue_tree(path: &std::path::Path, encoding: &str) -> Result<DialogueTree, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    build_dialogue_tree_bytes(&data, encoding)
}

/// Like [`build_dialogue_tree`] but on in-memory bytes.
pub fn build_dialogue_tree_bytes(data: &[u8], encoding: &str) -> Result<DialogueTree, String> {
    let size = data.len();
    if size < 24 || &data[0..4] != b"TES4" {
        return Err("Not a valid ESP/ESM file (missing TES4 header)".into());
    }
    let tes4_body = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let tes4_flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let is_localized = tes4_flags & FLAG_LOCALIZED != 0;
    let mut pos = 24 + tes4_body;

    let mut tree = DialogueTree::default();
    // (end_pos, grup_type, label)
    let mut grup_stack: Vec<(usize, u32, u32)> = Vec::new();

    while pos < size {
        while let Some(&(end, _, _)) = grup_stack.last() {
            if pos >= end {
                grup_stack.pop();
            } else {
                break;
            }
        }
        if pos + 8 > size {
            break;
        }
        let sig = &data[pos..pos + 4];
        let dsize = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;

        if sig == b"GRUP" {
            if pos + 24 > size {
                break;
            }
            let label = u32::from_le_bytes([data[pos + 8], data[pos + 9], data[pos + 10], data[pos + 11]]);
            let grup_type =
                u32::from_le_bytes([data[pos + 12], data[pos + 13], data[pos + 14], data[pos + 15]]);
            grup_stack.push((pos + dsize, grup_type, label));
            pos += 24;
            continue;
        }

        let rec_end = pos + 24 + dsize;
        if rec_end > size {
            break;
        }

        if sig == b"QUST" || sig == b"DIAL" || sig == b"INFO" {
            let flags = u32::from_le_bytes([data[pos + 8], data[pos + 9], data[pos + 10], data[pos + 11]]);
            let form_id = u32::from_le_bytes([
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            let mut body = data[pos + 24..rec_end].to_vec();
            if flags & FLAG_COMPRESSED != 0 {
                // compressed records store a 4-byte uncompressed size first
                if body.len() >= 4 {
                    if let Ok(decompressed) = inflate(&body[4..]) {
                        body = decompressed;
                    }
                }
            }

            let parent_dial = grup_stack
                .iter()
                .rev()
                .find(|(_, grup_type, _)| *grup_type == GRUP_TOPIC_CHILDREN)
                .map(|(_, _, label)| *label)
                .unwrap_or(0);

            parse_record(sig, form_id, &body, encoding, is_localized, &mut tree, parent_dial);
        }

        pos = rec_end;
    }

    order_topic_responses(&mut tree);
    Ok(tree)
}

fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut decoder = flate2::read::ZlibDecoder::new(data);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|e| format!("inflate: {e}"))?;
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn parse_record(
    sig: &[u8],
    form_id: u32,
    body: &[u8],
    encoding: &str,
    is_localized: bool,
    tree: &mut DialogueTree,
    parent_dial: u32,
) {
    let mut edid = String::new();
    let mut full = String::new();
    let mut qnam: u32 = 0;
    let mut pnam: u32 = 0;
    let mut nam1 = String::new();
    let mut rnam = String::new();

    let mut pos = 0usize;
    let mut next_size = 0usize;
    while pos < body.len() {
        if pos + 6 > body.len() {
            break;
        }
        let fsig = &body[pos..pos + 4];
        let mut fsize = u16::from_le_bytes([body[pos + 4], body[pos + 5]]) as usize;
        pos += 6;
        let actual = if next_size != 0 {
            let a = next_size;
            next_size = 0;
            a
        } else {
            std::mem::replace(&mut fsize, 0)
        };
        if pos + actual > body.len() {
            break;
        }
        let fdata = &body[pos..pos + actual];
        pos += actual;
        // a 0-sized field after an XXXX is the oversized field itself
        if actual == 0 && next_size == 0 && fsize == 0 {
            continue;
        }

        match fsig {
            b"XXXX" => {
                if fdata.len() >= 4 {
                    next_size = u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]) as usize;
                }
            }
            b"EDID" => edid = String::from_utf8_lossy(trim_nul(fdata)).to_string(),
            b"FULL" => full = decode_text(fdata, encoding, is_localized),
            b"QNAM" if fdata.len() >= 4 => {
                qnam = u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]);
            }
            b"PNAM" if fdata.len() >= 4 => {
                pnam = u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]);
            }
            b"NAM1" => nam1 = decode_text(fdata, encoding, is_localized),
            b"RNAM" => rnam = decode_text(fdata, encoding, is_localized),
            _ => {}
        }
    }

    let label = if !full.is_empty() {
        full
    } else if !edid.is_empty() {
        edid.clone()
    } else {
        format!("{form_id:08X}")
    };

    if sig == b"QUST" {
        tree.quests.insert(
            form_id,
            QuestNode {
                form_id,
                edid,
                name: label,
            },
        );
    } else if sig == b"DIAL" {
        tree.topics.insert(
            form_id,
            TopicNode {
                form_id,
                edid,
                name: label,
                quest_form_id: qnam,
            },
        );
    } else if sig == b"INFO" {
        tree.responses.insert(
            form_id,
            ResponseNode {
                form_id,
                edid,
                npc_line: nam1,
                player_prompt: rnam,
                prev_form_id: pnam,
                topic_form_id: parent_dial,
            },
        );
        tree.topic_responses.entry(parent_dial).or_default().push(form_id);
    }
}

fn decode_text(fdata: &[u8], encoding: &str, is_localized: bool) -> String {
    if fdata.is_empty() {
        return String::new();
    }
    if is_localized && fdata.len() == 4 {
        let sid = u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]);
        return format!("[StringID:{sid:08X}]");
    }
    let raw = trim_nul(fdata);
    if raw.is_empty() {
        return String::new();
    }
    match bs_core_encoding_decode(raw, encoding) {
        Some(text) => text,
        None => String::from_utf8_lossy(raw).to_string(),
    }
}

/// Decode through the crate's encoding table, falling back to lossy UTF-8.
fn bs_core_encoding_decode(raw: &[u8], encoding: &str) -> Option<String> {
    if encoding.eq_ignore_ascii_case("utf-8") {
        return std::str::from_utf8(raw).ok().map(str::to_string);
    }
    let decoder = crate::encoding::encoding_by_name(encoding)?;
    Some(decoder.decode(raw).0.into_owned())
}

fn trim_nul(data: &[u8]) -> &[u8] {
    match data.iter().rposition(|&b| b != 0) {
        Some(last) => &data[..=last],
        None => &[],
    }
}

/// Sort each topic's response list by `PNAM` chain order (roots first).
///
/// For each node at most one successor is followed — a first child wins and any
/// extra child of the same predecessor becomes a new chain root, matching the
/// Python original's behaviour on branching dialogue.
fn order_topic_responses(tree: &mut DialogueTree) {
    for resp_ids in tree.topic_responses.values_mut() {
        let resp_set: std::collections::HashSet<u32> = resp_ids.iter().copied().collect();
        let mut successor: HashMap<u32, u32> = HashMap::new();
        let mut extra_roots: Vec<u32> = Vec::new();

        for fid in resp_ids.iter() {
            if let Some(node) = tree.responses.get(fid) {
                if node.prev_form_id != 0 && resp_set.contains(&node.prev_form_id) {
                    match successor.get(&node.prev_form_id) {
                        None => {
                            successor.insert(node.prev_form_id, *fid);
                        }
                        Some(_) => extra_roots.push(*fid),
                    }
                }
            }
        }

        let roots: Vec<u32> = resp_ids
            .iter()
            .copied()
            .filter(|fid| {
                tree.responses
                    .get(fid)
                    .map(|node| {
                        node.prev_form_id == 0 || !resp_set.contains(&node.prev_form_id)
                    })
                    .unwrap_or(true)
            })
            .collect();

        let mut ordered: Vec<u32> = Vec::with_capacity(resp_ids.len());
        let mut placed: std::collections::HashSet<u32> = std::collections::HashSet::new();

        // iterative chain follow (the Python version recursed)
        let follow = |start: u32, ordered: &mut Vec<u32>, placed: &mut std::collections::HashSet<u32>| {
            let mut current = Some(start);
            while let Some(fid) = current {
                if placed.contains(&fid) || !resp_set.contains(&fid) {
                    break;
                }
                placed.insert(fid);
                ordered.push(fid);
                current = successor.get(&fid).copied();
            }
        };

        for root in roots {
            follow(root, &mut ordered, &mut placed);
        }
        for root in extra_roots {
            if !placed.contains(&root) {
                follow(root, &mut ordered, &mut placed);
            }
        }
        for fid in resp_ids.iter() {
            if !placed.contains(fid) {
                ordered.push(*fid);
            }
        }

        *resp_ids = ordered;
    }
}
