//! Descent layout law and the per-project census walks. (Split from `store.rs`, 2026-12-25.)

use super::census::{CensusBuilder, Claim, file_sha256, verify_source};
use super::identity::{validate_identity, validate_lock};
use super::support::{GENRE_PACKS, canonical_json, req_text, valid_id};
use super::*;

pub(super) const MAX_FLOORS: usize = 64;
pub(super) const MAX_CHAMBERS_PER_FLOOR: usize = 64;
pub(super) const MAX_DOORS_PER_FLOOR: usize = 128;
pub(super) const MAX_ENTRY_POINTS_PER_FLOOR: usize = 128;

/// One descent-law refusal, naming the offending id.
pub(super) fn descent_violation(message: String) -> StoreError {
    StoreError::new("descent_violation", message)
}

/// SYS-09 — the descent law, transcribed from the Owner's
/// D-1659 ruling text (Rung 1 gate pack,
/// source-notes/descent-d1659.md), not from the plan's
/// paraphrase. The ruling says:
///
/// - "Each floor is a dungeon/cave level with doors/entry
///   points" and "doors and entry points are first-class
///   architecture, not decoration" → every floor declares at
///   least one entry point, and every door resolves on both
///   sides (both chambers it joins are declared chambers of
///   the same floor).
/// - "Cave/dungeon chambers are the floor form" → every floor
///   declares at least one chamber.
/// - "the player descends and ascends between floors" →
///   movement between floors is two-way: each adjacent pair
///   of floors is joined by a stairs edge whose direction is
///   `both`.
/// - "Niflheim is about the descent" as one standing
///   structure of floors in order → the floors form an
///   unbroken chain: stairs edges pair adjacent floors only,
///   and every adjacent pair is paired (no floor is skipped).
///
/// Bounds (floors ≤ 64, chambers ≤ 64 per floor, doors ≤ 128
/// per floor) and the `descent_violation` code are the plan's
/// NAR-04: the level's narrative half. Trigger `dialogue`
/// fields name authored dialogues; `layout.narrative` composes
/// chambers with scene and dialogue records; `layout.encounters`
/// places encounters in declared chambers against declared
/// systems. Every reference resolves or the compose refuses.
pub(super) fn validate_level_narrative(
    store: &Store,
    project_id: &str,
    layout: &Value,
    triggers: &[Value],
) -> StoreResult<()> {
    let dialogue_ids: Vec<String> = store
        .read_family_records(project_id, "narrative")?
        .into_iter()
        .filter(|(_, r)| r.get("record_type").and_then(Value::as_str) == Some("meister_dialogue"))
        .filter_map(|(_, r)| {
            r.get("dialogue_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let scene_ids: Vec<String> = store
        .read_family_records(project_id, "scenes")?
        .into_iter()
        .filter_map(|(_, r)| {
            r.get("scene_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let system_ids: Vec<String> = store
        .read_system_records(project_id)?
        .into_iter()
        .filter_map(|(_, r)| {
            r.get("system_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    // floor_id -> chamber ids, from the layout itself.
    let mut chambers_of: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(floors) = layout.get("floors").and_then(Value::as_array) {
        for floor in floors {
            let floor_id = floor
                .get("floor_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let chambers = floor
                .get("chambers")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|c| c.get("id").and_then(Value::as_str).map(str::to_string))
                        .collect::<Vec<String>>()
                })
                .unwrap_or_default();
            chambers_of.push((floor_id, chambers));
        }
    }
    let chamber_known = |floor_id: &str, chamber: &str| -> bool {
        chambers_of
            .iter()
            .any(|(f, cs)| f == floor_id && cs.iter().any(|c| c == chamber))
    };
    for trigger in triggers {
        if let Some(d) = trigger.get("dialogue").filter(|v| !v.is_null()) {
            let d = d.as_str().ok_or_else(|| {
                StoreError::invalid_record("trigger dialogue must be a dialogue id string")
            })?;
            if !dialogue_ids.iter().any(|i| i == d) {
                return Err(StoreError::new(
                    "graph_dangling_ref",
                    format!("trigger names undeclared dialogue {d}"),
                ));
            }
        }
    }
    if let Some(narrative) = layout.get("narrative").filter(|v| !v.is_null()) {
        let entries = narrative.as_array().ok_or_else(|| {
            StoreError::invalid_record("layout narrative must be an array of chamber compositions")
        })?;
        for entry in entries {
            let floor_id = req_text(entry, "floor_id", MAX_ID_CHARS)?;
            let chamber = req_text(entry, "chamber", MAX_ID_CHARS)?;
            if !chamber_known(&floor_id, &chamber) {
                return Err(StoreError::new(
                    "descent_violation",
                    format!(
                        "narrative composition names chamber {chamber}                          of undeclared floor {floor_id}"
                    ),
                ));
            }
            if let Some(s) = entry.get("scene_id") {
                let s = s.as_str().ok_or_else(|| {
                    StoreError::invalid_record("composition scene_id must be a string")
                })?;
                if !scene_ids.iter().any(|i| i == s) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("composition names undeclared scene {s}"),
                    ));
                }
            }
            if let Some(d) = entry.get("dialogue_id") {
                let d = d.as_str().ok_or_else(|| {
                    StoreError::invalid_record("composition dialogue_id must be a string")
                })?;
                if !dialogue_ids.iter().any(|i| i == d) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("composition names undeclared dialogue {d}"),
                    ));
                }
            }
        }
    }
    if let Some(encounters) = layout.get("encounters").filter(|v| !v.is_null()) {
        let encounters = encounters
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("layout encounters must be an array"))?;
        for encounter in encounters {
            let id = req_text(encounter, "id", MAX_ID_CHARS)?;
            let floor_id = req_text(encounter, "floor_id", MAX_ID_CHARS)?;
            let chamber = req_text(encounter, "chamber", MAX_ID_CHARS)?;
            if !chamber_known(&floor_id, &chamber) {
                return Err(StoreError::new(
                    "descent_violation",
                    format!(
                        "encounter {id} placed in chamber {chamber}                          of undeclared floor {floor_id}"
                    ),
                ));
            }
            if let Some(s) = encounter.get("system_id") {
                let s = s.as_str().ok_or_else(|| {
                    StoreError::invalid_record("encounter system_id must be a string")
                })?;
                if !system_ids.iter().any(|i| i == s) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("encounter {id} names undeclared system {s}"),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// SYS-11b: a chamber may name the scene record that carries
/// its content (`scene_id`). Every such reference resolves to a
/// scene record of this project at compose, or the compose is
/// refused with the referencing chamber and the missing scene
/// both named. Chambers without a `scene_id` compose as before.
pub(super) fn validate_chamber_scenes(
    store: &Store,
    project_id: &str,
    level_id: &str,
    layout: &Value,
) -> StoreResult<()> {
    let Some(floors) = layout.get("floors").and_then(Value::as_array) else {
        return Ok(());
    };
    let mut scene_ids: Option<BTreeSet<String>> = None;
    for floor in floors {
        let floor_id = floor["floor_id"].as_str().unwrap_or_default();
        let Some(chambers) = floor["chambers"].as_array() else {
            continue;
        };
        for chamber in chambers {
            let Some(scene) = chamber.get("scene_id") else {
                continue;
            };
            let chamber_id = chamber["id"].as_str().unwrap_or_default();
            let scene = scene.as_str().ok_or_else(|| {
                StoreError::invalid_record(format!(
                    "chamber {chamber_id} scene_id must be a scene id string"
                ))
            })?;
            // Read the scene family once, and only when a
            // chamber references it.
            if scene_ids.is_none() {
                scene_ids = Some(
                    store
                        .read_family_records(project_id, "scenes")?
                        .into_iter()
                        .filter_map(|(_, r)| r["scene_id"].as_str().map(str::to_string))
                        .collect(),
                );
            }
            if !scene_ids.as_ref().is_some_and(|ids| ids.contains(scene)) {
                return Err(StoreError::new(
                    "graph_dangling_ref",
                    format!(
                        "level {level_id} floor {floor_id} chamber {chamber_id} references scene \
                         {scene}, which is not a scene record of project {project_id}"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// SYS-09 contract. Progression gates must name declared
/// progression_dag systems and minigame placements declared
/// minigame systems (the plan's SYS-09 references).
///
/// Returns the floor count.
pub(super) fn validate_descent_layout(
    layout: &Value,
    dag_ids: &BTreeSet<String>,
    minigame_ids: &BTreeSet<String>,
) -> StoreResult<usize> {
    let floors = layout["floors"]
        .as_array()
        .ok_or_else(|| StoreError::invalid_record("a level layout declares its floors"))?;
    if floors.len() > MAX_FLOORS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!("{} floors exceeds the bound of {MAX_FLOORS}", floors.len()),
        ));
    }
    if floors.is_empty() {
        return Err(descent_violation(
            "a level declares at least one floor".to_string(),
        ));
    }
    let mut floor_ids: Vec<String> = Vec::new();
    for floor in floors {
        let floor_id = valid_id(&req_text(floor, "floor_id", MAX_ID_CHARS)?)?;
        if floor_ids.contains(&floor_id) {
            return Err(StoreError::invalid_record(format!(
                "floor {floor_id} is declared twice"
            )));
        }
        let chambers = floor["chambers"].as_array().ok_or_else(|| {
            StoreError::invalid_record(format!("floor {floor_id} declares its chambers"))
        })?;
        if chambers.len() > MAX_CHAMBERS_PER_FLOOR {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "floor {floor_id} has {} chambers, over the bound of {MAX_CHAMBERS_PER_FLOOR}",
                    chambers.len()
                ),
            ));
        }
        if chambers.is_empty() {
            return Err(descent_violation(format!(
                "floor {floor_id} declares no chambers: cave/dungeon chambers are the floor form (D-1659)"
            )));
        }
        let mut chamber_ids: BTreeSet<String> = BTreeSet::new();
        for chamber in chambers {
            let raw = chamber["id"]
                .as_str()
                .ok_or_else(|| StoreError::invalid_record("chambers carry string ids"))?;
            chamber_ids.insert(valid_id(raw)?);
        }
        let entry_points = floor["entry_points"].as_array().ok_or_else(|| {
            StoreError::invalid_record(format!("floor {floor_id} declares its entry points"))
        })?;
        if entry_points.len() > MAX_ENTRY_POINTS_PER_FLOOR {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "floor {floor_id} has {} entry points, over the bound of {MAX_ENTRY_POINTS_PER_FLOOR}",
                    entry_points.len()
                ),
            ));
        }
        if entry_points.is_empty() {
            return Err(descent_violation(format!(
                "floor {floor_id} declares no entry point: doors and entry points are first-class architecture (D-1659)"
            )));
        }
        if let Some(doors) = floor.get("doors") {
            let doors = doors.as_array().ok_or_else(|| {
                StoreError::invalid_record(format!("floor {floor_id} doors must be an array"))
            })?;
            if doors.len() > MAX_DOORS_PER_FLOOR {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!(
                        "floor {floor_id} has {} doors, over the bound of {MAX_DOORS_PER_FLOOR}",
                        doors.len()
                    ),
                ));
            }
            for door in doors {
                let door_id = req_text(door, "id", MAX_ID_CHARS)?;
                let between = door["between"].as_array().ok_or_else(|| {
                    StoreError::invalid_record(format!(
                        "door {door_id} names the two chambers it joins"
                    ))
                })?;
                let sides: Vec<&str> = between.iter().filter_map(Value::as_str).collect();
                if sides.len() != 2 || !sides.iter().all(|s| chamber_ids.contains(*s)) {
                    return Err(descent_violation(format!(
                        "door {door_id} on floor {floor_id} does not resolve on both sides"
                    )));
                }
            }
        }
        floor_ids.push(floor_id);
    }
    // Stairs edges pair the floors into the descent's chain.
    let stairs: &[Value] = match layout.get("stairs") {
        Some(value) => value
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("stairs must be an array of edges"))?,
        None => &[],
    };
    let mut paired: BTreeSet<(usize, usize)> = BTreeSet::new();
    for edge in stairs {
        let edge_id = req_text(edge, "id", MAX_ID_CHARS)?;
        let from = req_text(edge, "from_floor", MAX_ID_CHARS)?;
        let to = req_text(edge, "to_floor", MAX_ID_CHARS)?;
        let (Some(from_idx), Some(to_idx)) = (
            floor_ids.iter().position(|f| f == &from),
            floor_ids.iter().position(|f| f == &to),
        ) else {
            return Err(descent_violation(format!(
                "stairs edge {edge_id} names an undeclared floor"
            )));
        };
        if to_idx != from_idx + 1 {
            return Err(descent_violation(format!(
                "stairs edge {edge_id} does not pair adjacent floors in descent order: no floor is skipped"
            )));
        }
        if edge["direction"].as_str() != Some("both") {
            return Err(descent_violation(format!(
                "stairs edge {edge_id} is not two-way: the player descends and ascends between floors (D-1659)"
            )));
        }
        paired.insert((from_idx, to_idx));
    }
    for i in 0..floor_ids.len() - 1 {
        if !paired.contains(&(i, i + 1)) {
            return Err(descent_violation(format!(
                "no stairs edge pairs floor {} with floor {}",
                floor_ids[i],
                floor_ids[i + 1]
            )));
        }
    }
    // Progression gates and minigame placements reference
    // declared systems.
    for (field, declared, what) in [
        ("gates", dag_ids, "progression gate"),
        ("minigames", minigame_ids, "minigame placement"),
    ] {
        if let Some(list) = layout.get(field) {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record(format!("{field} must be an array")))?;
            for entry in list {
                let entry_id = req_text(entry, "id", MAX_ID_CHARS)?;
                let system_id = req_text(entry, "system_id", MAX_ID_CHARS)?;
                if !declared.contains(&system_id) {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("{what} {entry_id} names undeclared system {system_id}"),
                    ));
                }
            }
        }
    }
    Ok(floors.len())
}

pub(super) fn census_project(
    b: &mut CensusBuilder,
    project: &Value,
    project_dir: &Path,
    project_sha: &Option<String>,
) {
    let envelope = &project["envelope"];
    let lane_ok = envelope["origin_lane"].as_str() == Some("qompass")
        && envelope["content_label"].as_str() == Some("sfw")
        && envelope["evidence"]
            .as_str()
            .is_some_and(|e| !e.trim().is_empty());
    b.check(Claim {
        id: "project:lane_stamp".to_string(),
        subject: "project".to_string(),
        claim: "project record is born qompass/sfw with evidence".to_string(),
        value: json!(lane_ok),
        source_artifact: "project.json".to_string(),
        source_sha256: project_sha.clone(),
        verified: lane_ok && project_sha.is_some(),
        detail: if lane_ok {
            "lane stamp present".to_string()
        } else {
            "lane stamp missing or wrong".to_string()
        },
    });
    let genre = project["genre_pack"].as_str().unwrap_or("");
    b.check(Claim {
        id: "project:genre_pack".to_string(),
        subject: "project".to_string(),
        claim: "primary genre pack is a known category".to_string(),
        value: json!(genre),
        source_artifact: "project.json".to_string(),
        source_sha256: project_sha.clone(),
        verified: GENRE_PACKS.contains(&genre),
        detail: "genre pack checked against the thirteen categories".to_string(),
    });
    let facts = project["canon"].as_array().cloned().unwrap_or_default();
    for fact in &facts {
        let id = fact["id"].as_str().unwrap_or("?");
        let source = fact["source_artifact"].as_str().unwrap_or("");
        let expected = fact["source_sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!("canon_fact:{id}"),
            subject: "canon_fact".to_string(),
            claim: fact["statement"].as_str().unwrap_or("").to_string(),
            value: fact["value"].clone(),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
}

pub(super) fn census_cast(
    b: &mut CensusBuilder,
    store: &Store,
    project_id: &str,
    project_dir: &Path,
    record: &Value,
) -> (usize, usize, usize) {
    let character_id = record["character_id"].as_str().unwrap_or("?");
    let file = store.cast_file(project_id, character_id);
    let rel = format!("cast/{character_id}.json");
    let file_sha = file_sha256(&file);
    let identity = &record["identity"];
    let governance = validate_identity(identity);
    b.check(Claim {
        id: format!("cast:{character_id}:governance"),
        subject: character_id.to_string(),
        claim: "identity record satisfies the canon governance rules".to_string(),
        value: json!(governance.is_ok()),
        source_artifact: rel.clone(),
        source_sha256: file_sha.clone(),
        verified: governance.is_ok(),
        detail: governance
            .as_ref()
            .err()
            .map_or("governance rules hold".to_string(), |e| e.message.clone()),
    });
    let mut governing_refs = 0usize;
    for field in [
        "governing_references",
        "appearance_references",
        "rig_references",
    ] {
        for reference in identity[field].as_array().cloned().unwrap_or_default() {
            if field == "governing_references" {
                governing_refs += 1;
            }
            let source = reference["path"].as_str().unwrap_or("");
            let expected = reference["sha256"].as_str().unwrap_or("");
            let (ok, detail) = verify_source(project_dir, source, expected);
            b.check(Claim {
                id: format!(
                    "cast:{character_id}:{field}:{}",
                    reference["id"].as_str().unwrap_or("?")
                ),
                subject: character_id.to_string(),
                claim: format!("{field} entry carries its recorded hash"),
                value: json!(expected),
                source_artifact: source.to_string(),
                source_sha256: Some(expected.to_string()),
                verified: ok,
                detail,
            });
        }
    }
    let mut chain_entries = 0usize;
    for entry in identity["media_chain"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        chain_entries += 1;
        let source = entry["path"].as_str().unwrap_or("");
        let expected = entry["sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!(
                "cast:{character_id}:media_chain:{}",
                entry["snapshot_id"].as_str().unwrap_or("?")
            ),
            subject: character_id.to_string(),
            claim: "keeper-chain entry carries its recorded hash".to_string(),
            value: json!(entry["status"]),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    for variant in identity["quarantined_variants"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let source = variant["path"].as_str().unwrap_or("");
        let expected = variant["sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!(
                "cast:{character_id}:quarantined:{}",
                variant["id"].as_str().unwrap_or("?")
            ),
            subject: character_id.to_string(),
            claim: "quarantined variant is manifested with its hash and ruling".to_string(),
            value: json!(variant["ruling_ref"]),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    let locks = census_lock(b, project_dir, character_id, record);
    (locks, governing_refs, chain_entries)
}

pub(super) fn census_lock(
    b: &mut CensusBuilder,
    project_dir: &Path,
    character_id: &str,
    record: &Value,
) -> usize {
    let Some(lock) = record.get("identity_lock").filter(|v| !v.is_null()) else {
        b.check(Claim {
            id: format!("cast:{character_id}:identity_lock"),
            subject: character_id.to_string(),
            claim: "character is identity-locked before detail work (D-1410)".to_string(),
            value: json!(false),
            source_artifact: format!("cast/{character_id}.json"),
            source_sha256: None,
            verified: false,
            detail: "no identity lock on record".to_string(),
        });
        return 0;
    };
    let mut unsigned = lock.clone();
    if let Some(obj) = unsigned.as_object_mut() {
        obj.remove("lock_hash");
        obj.remove("locked_by_tool");
    }
    let recomputed = sha256_hex(canonical_json(&unsigned).as_bytes());
    let stored = lock["lock_hash"].as_str().unwrap_or("");
    b.check(Claim {
        id: format!("cast:{character_id}:lock_hash"),
        subject: character_id.to_string(),
        claim: "stored lock hash recomputes from the lock record".to_string(),
        value: json!(stored),
        source_artifact: format!("cast/{character_id}.json"),
        source_sha256: None,
        verified: recomputed == stored,
        detail: "lock hash recomputed by the census".to_string(),
    });
    let lock_valid = validate_lock(lock, &record["identity"]);
    b.check(Claim {
        id: format!("cast:{character_id}:lock_shape"),
        subject: character_id.to_string(),
        claim: "lock still satisfies the D-1410 lock contract".to_string(),
        value: json!(lock_valid.is_ok()),
        source_artifact: format!("cast/{character_id}.json"),
        source_sha256: None,
        verified: lock_valid.is_ok(),
        detail: lock_valid
            .as_ref()
            .err()
            .map_or("lock contract holds".to_string(), |e| e.message.clone()),
    });
    for field in ["silhouette", "face_proportions", "body_proportions"] {
        let source = lock[field]["source_artifact"].as_str().unwrap_or("");
        let expected = lock[field]["source_sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!("cast:{character_id}:lock:{field}"),
            subject: character_id.to_string(),
            claim: format!("lock {field} source carries its recorded hash"),
            value: json!(expected),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    for colour in lock["palette"].as_array().cloned().unwrap_or_default() {
        let source = colour["source_artifact"].as_str().unwrap_or("");
        let expected = colour["source_sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!(
                "cast:{character_id}:lock:palette:{}",
                colour["name"].as_str().unwrap_or("?")
            ),
            subject: character_id.to_string(),
            claim: "lock palette colour source carries its recorded hash".to_string(),
            value: json!(colour["hex"]),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
    let thumb = &lock["thumbnail_recognizability"];
    let source = thumb["source_artifact"].as_str().unwrap_or("");
    let expected = thumb["source_sha256"].as_str().unwrap_or("");
    let (ok, detail) = verify_source(project_dir, source, expected);
    b.check(Claim {
        id: format!("cast:{character_id}:lock:thumbnail"),
        subject: character_id.to_string(),
        claim: "thumbnail recognisability evidence carries its recorded hash".to_string(),
        value: json!({
            "width_px": thumb["width_px"],
            "height_px": thumb["height_px"],
            "recognisable": thumb["recognisable"],
        }),
        source_artifact: source.to_string(),
        source_sha256: Some(expected.to_string()),
        verified: ok,
        detail,
    });
    1
}
