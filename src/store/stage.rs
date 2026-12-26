//! STAGE-01 - the STAGE scene idiom as executable law. (Split from `store.rs`, 2026-12-25.)

use super::support::{req_text, valid_id};
use super::*;

// STAGE-01 — the STAGE scene idiom as executable law.
//
// The idiom, as ruled (D-1658, Owner, 2026-11-16): a continuous
// inhabited place in layered depth planes — dark sky/canopy, a
// silhouette plane, mid-ground, a ground band the character
// stands WITHIN, a foreground lip overlapping the bottom of
// the frame; the character valued into the scene's own
// darkness, not pasted before a backdrop. Niflheim's Descent
// transposes the far planes into the room: the vault's back
// wall carries the far role, and the rest carry over by name.
//
// `stage_shape` is the define-time half (bounded tables, typed
// fields — a scene may be authored before it is sound, exactly
// as a graph may). `stage_verdict` is the validate-time half:
// every check is a transcription of a convicted or cured form
// from the Niflheim scene rounds (the R3-S5 diagnosis,
// convictions C1–C7, and the R3-S6 cure the Owner passed at
// S0 on 2026-11-18), never an invented rule:
//
//   C1  the floor read as a second wall (elevation geometry)
//       → the rig's projection is the ruled one-point.
//   C2  no enclosure; the frame cropped the room (rig scale
//       1080 milli cut the doors at the frame edge)
//       → framing is the full room at rest scale 1000.
//   C3  contradictory scale laws (R3-S5's figure stood at
//       1.41x its door's height)
//       → no figure part reaches a door part's height.
//   C4  doors made of UI parchment (lit to the panel's own
//       value) → a door's leaf/plaque is never the UI
//       parchment; doors are architecture (D-1659).
//   C5  figures not valued into the dark; no light source
//       → at least one declared light source, anchored to a
//       declared part, its stone cap at or below the room key
//       (the S4 fix capped the camp stone at 850 milli; above
//       1000 the pool outshines the room, the S4 halo).
//   C6  the centre glued to the wall line → the light anchor's
//       depth is never the wall foot (the cure: mid-floor).
//   C7  a standing panel is a second picture of the room
//       (D-1672) → the only panel form is the Guide pop-up.
//
// Below-bar rows (findings, never refusals — the measured
// values are the cured record's own, transcribed from the
// R3-S6 pack; a record repeating them surfaces the named
// finding instead of passing silently):
//
//   S15 light: the cure runs ONE warm source in one grade
//       (bar: several warm sources in one grade). A mixed
//       grade flags on the same row, as does a document-
//       bright room: mean luminance bar 100000 milli — the
//       D-1676 reference sits at 33100, R3-S5's convicted
//       floor at 158200, the cure at 42800.
//   S16 architecture-to-figure scale: the cure's smallest
//       door stands 270 units against the tallest figure's
//       248 (ratio 1088 milli, the pack's ≈1.09x). Bar 1500
//       (proposed): the
//       reference's architecture dwarfs its figures
//       (figures ≈0.35–0.40 of frame height), floored
//       conservatively at 1.5x.
//   S17 foreground plane: D-1658 names a foreground lip; the
//       cured room has none yet, so its absence flags until
//       a record carries the plane.
//   S18 Guide plate: the bar is a dark plate with bracketed
//       serif rows; the cure still renders parchment/sans.
//
// Rows that are eye-judgements (A15) stay verdict-pack items,
// not validators: nothing here scores aliveness or beauty.
// All fractions are integer milli-units (x1000), the estate's
// record convention — no floats in records.

pub(super) const MAX_STAGE_TABLES: usize = 16;
pub(super) const MAX_STAGE_PARTS_PER_TABLE: usize = 64;
pub(super) const MAX_STAGE_PLACEMENTS: usize = 256;
pub(super) const MAX_STAGE_LIGHT_SOURCES: i64 = 64;
pub(super) const MAX_STAGE_HEIGHT_UNITS: i64 = 100_000;
pub(super) const MAX_STAGE_COORD: i64 = 1_000_000;
pub(super) const MAX_STAGE_REF_CHARS: usize = 160;
pub(super) const MAX_LUMINANCE_MILLI: i64 = 255_000;
/// Depth planes far to near: D-1658's layered planes, with
/// the Descent's back wall transposed in at the far role.
pub(super) const STAGE_PLANES: [&str; 6] = [
    "canopy",
    "silhouette",
    "back-wall",
    "mid-ground",
    "ground-band",
    "foreground-lip",
];
/// Planes that satisfy D-1658's far role.
pub(super) const STAGE_FAR_PLANES: [&str; 3] = ["canopy", "silhouette", "back-wall"];
/// The cured rig's at-rest scale: the whole room in frame (C2).
pub(super) const STAGE_CAMERA_SCALE_MILLI: i64 = 1_000;
/// The light-cap ceiling (C5): at 1000 milli a pool matches
/// the room key; the cure runs its camp stone at 850.
pub(super) const STAGE_LIGHT_CAP_MAX_MILLI: i64 = 1_000;
/// S16's proposed bar, milli: architecture stands at least
/// 1.5x the tallest figure (see the transcription note).
pub(super) const STAGE_RATIO_BAR_MILLI: i64 = 1_500;
/// S15's proposed bar, milli: a room whose mean luminance
/// passes 100.0 is document-bright, nearer R3-S5's convicted
/// 158.2 than the reference's 33.1.
pub(super) const STAGE_GRADE_MEAN_BAR_MILLI: i64 = 100_000;

/// The validate-time STAGE verdict: refusal codes (merged
/// into the scene verdict's refusals by the caller) plus the
/// full findings array — refusals and below-bar rows alike,
/// each carrying its row id and, for measured rows, the
/// record's value against the bar, both in milli-units.
pub(super) struct StageVerdict {
    pub(super) refusal_codes: Vec<String>,
    pub(super) findings: Vec<Value>,
}

impl StageVerdict {
    pub(super) fn new() -> StageVerdict {
        StageVerdict {
            refusal_codes: Vec::new(),
            findings: Vec::new(),
        }
    }

    pub(super) fn record(
        &mut self,
        row: &str,
        code: &str,
        severity: &str,
        detail: String,
        measured: Option<(i64, i64)>,
    ) {
        if severity == "refusal" {
            self.refusal_codes.push(code.to_string());
        }
        let mut finding = json!({
            "row": row,
            "code": code,
            "severity": severity,
            "detail": detail,
        });
        if let Some((measured_milli, bar_milli)) = measured {
            finding["measured_milli"] = json!(measured_milli);
            finding["bar_milli"] = json!(bar_milli);
        }
        self.findings.push(finding);
    }

    pub(super) fn refuse(&mut self, row: &str, code: &str, detail: String) {
        self.record(row, code, "refusal", detail, None);
    }

    pub(super) fn flag(&mut self, row: &str, code: &str, detail: String) {
        self.record(row, code, "below_bar", detail, None);
    }

    pub(super) fn flag_measured(
        &mut self,
        row: &str,
        code: &str,
        detail: String,
        measured_milli: i64,
        bar_milli: i64,
    ) {
        self.record(
            row,
            code,
            "below_bar",
            detail,
            Some((measured_milli, bar_milli)),
        );
    }
}

/// A string field on a stage sub-object, read defensively.
pub(super) fn stage_str<'a>(obj: &'a Value, field: &str) -> Option<&'a str> {
    obj.get(field).and_then(Value::as_str)
}

/// An integer field on a stage sub-object, read defensively.
pub(super) fn stage_num(obj: &Value, field: &str) -> Option<i64> {
    obj.get(field).and_then(Value::as_i64)
}

/// A required bounded integer field on a stage sub-object
/// (define-time shape).
pub(super) fn stage_i64_field(obj: &Value, field: &str, min: i64, max: i64) -> StoreResult<i64> {
    let value = obj.get(field).and_then(Value::as_i64).ok_or_else(|| {
        StoreError::invalid_record(format!("stage field {field} must be an integer"))
    })?;
    if !(min..=max).contains(&value) {
        return Err(StoreError::new(
            "bound_exceeded",
            format!("stage field {field} is {value}; the bound is {min}..={max}"),
        ));
    }
    Ok(value)
}

/// The define-time half of STAGE-01: shape only — bounded
/// part tables, a typed rig and composition, the plane
/// vocabulary. Whether the declared values ARE the idiom is
/// `stage_verdict`'s question, never define's.
pub(super) fn stage_shape(stage: &Value) -> StoreResult<()> {
    let tables = stage
        .get("part_tables")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("stage part_tables must be an array"))?;
    if tables.len() > MAX_STAGE_TABLES {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "stage part_tables has {} entries; the bound is {MAX_STAGE_TABLES}",
                tables.len()
            ),
        ));
    }
    let mut table_ids = BTreeSet::new();
    for table in tables {
        stage_table_shape(table, &mut table_ids)?;
    }
    let rig = stage
        .get("camera_rig")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("stage camera_rig must be an object"))?;
    req_text(rig, "projection", MAX_ID_CHARS)?;
    req_text(rig, "framing", MAX_ID_CHARS)?;
    stage_i64_field(rig, "scale_milli", 1, MAX_STAGE_HEIGHT_UNITS)?;
    let vp = rig
        .get("vanishing_point")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("camera_rig vanishing_point must be [x, y]"))?;
    let vp_bounded = vp.len() == 2
        && vp.iter().all(|c| {
            c.as_i64()
                .is_some_and(|n| (-MAX_STAGE_COORD..=MAX_STAGE_COORD).contains(&n))
        });
    if !vp_bounded {
        return Err(StoreError::invalid_record(
            "camera_rig vanishing_point must be two bounded integers",
        ));
    }
    let composition = stage
        .get("composition")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("stage composition must be an object"))?;
    stage_composition_shape(composition)
}

/// One part table's define-time shape: a named table of
/// named, kinded parts; heights, when declared, are bounded
/// positive integers (the scale law reads them at verdict).
pub(super) fn stage_table_shape(
    table: &Value,
    table_ids: &mut BTreeSet<String>,
) -> StoreResult<()> {
    let table_id = req_text(table, "table_id", MAX_ID_CHARS)?;
    valid_id(&table_id)?;
    if !table_ids.insert(table_id.clone()) {
        return Err(StoreError::invalid_record(format!(
            "duplicate stage part table {table_id}"
        )));
    }
    let parts = table
        .get("parts")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("stage table parts must be an array"))?;
    if parts.len() > MAX_STAGE_PARTS_PER_TABLE {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "stage table {table_id} has {} parts; the bound is {MAX_STAGE_PARTS_PER_TABLE}",
                parts.len()
            ),
        ));
    }
    let mut part_ids = BTreeSet::new();
    for part in parts {
        let part_id = req_text(part, "part_id", MAX_ID_CHARS)?;
        valid_id(&part_id)?;
        req_text(part, "kind", MAX_ID_CHARS)?;
        if !part_ids.insert(part_id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "duplicate stage part {part_id} in table {table_id}"
            )));
        }
        if part.get("height_units").is_some() {
            stage_i64_field(part, "height_units", 1, MAX_STAGE_HEIGHT_UNITS)?;
        }
    }
    Ok(())
}

/// The composition's define-time shape: the ruled plane
/// vocabulary without duplicates, the typed grounding /
/// panel / plate / light / luminance fields, and bounded
/// placements citing parts by `table:part` reference.
pub(super) fn stage_composition_shape(composition: &Value) -> StoreResult<()> {
    let planes = composition
        .get("depth_planes")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("composition depth_planes must be an array"))?;
    if planes.len() > STAGE_PLANES.len() {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "composition depth_planes has {} entries; the bound is {}",
                planes.len(),
                STAGE_PLANES.len()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    for plane in planes {
        let plane = plane.as_str().ok_or_else(|| {
            StoreError::invalid_record("composition depth planes must be strings")
        })?;
        if !STAGE_PLANES.contains(&plane) {
            return Err(StoreError::invalid_record(format!(
                "composition depth plane {plane} is not in the ruled plane vocabulary"
            )));
        }
        if !seen.insert(plane) {
            return Err(StoreError::invalid_record(format!(
                "duplicate composition depth plane {plane}"
            )));
        }
    }
    req_text(composition, "figure_grounding", MAX_ID_CHARS)?;
    req_text(composition, "panel_form", MAX_ID_CHARS)?;
    let plate = composition
        .get("guide_plate")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("composition guide_plate must be an object"))?;
    req_text(plate, "surface", MAX_ID_CHARS)?;
    req_text(plate, "typeface", MAX_ID_CHARS)?;
    let light = composition
        .get("light")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("composition light must be an object"))?;
    stage_i64_field(light, "sources", 0, MAX_STAGE_LIGHT_SOURCES)?;
    req_text(light, "grade", MAX_ID_CHARS)?;
    req_text(light, "anchor_ref", MAX_STAGE_REF_CHARS)?;
    req_text(light, "anchor_depth", MAX_ID_CHARS)?;
    if light.get("stone_cap_milli").is_some() {
        stage_i64_field(light, "stone_cap_milli", 0, MAX_STAGE_HEIGHT_UNITS)?;
    }
    let luminance = composition
        .get("luminance_milli")
        .filter(|v| v.is_object())
        .ok_or_else(|| {
            StoreError::invalid_record("composition luminance_milli must be an object")
        })?;
    for field in ["mean", "median", "p95"] {
        stage_i64_field(luminance, field, 0, MAX_LUMINANCE_MILLI)?;
    }
    if let Some(placements) = composition.get("placements") {
        let placements = placements
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("composition placements must be an array"))?;
        if placements.len() > MAX_STAGE_PLACEMENTS {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "composition placements has {} entries; the bound is {MAX_STAGE_PLACEMENTS}",
                    placements.len()
                ),
            ));
        }
        for placement in placements {
            req_text(placement, "part_ref", MAX_STAGE_REF_CHARS)?;
            req_text(placement, "plane", MAX_ID_CHARS)?;
            req_text(placement, "depth_band", MAX_ID_CHARS)?;
        }
    }
    Ok(())
}

/// The validate-time half of STAGE-01: the embeddedness
/// verdict over a stored stage block (see the transcription
/// note above). Defensive by construction — a record written
/// behind the server's back with a malformed block earns one
/// `invalid_record` refusal, never a panic.
pub(super) fn stage_verdict(stage: &Value, scene_id: &str) -> StageVerdict {
    let mut verdict = StageVerdict::new();
    let Some(rig) = stage.get("camera_rig").filter(|v| v.is_object()) else {
        verdict.refuse(
            "SHAPE",
            "invalid_record",
            format!("scene {scene_id} stage block carries no camera_rig object"),
        );
        return verdict;
    };
    let Some(composition) = stage.get("composition").filter(|v| v.is_object()) else {
        verdict.refuse(
            "SHAPE",
            "invalid_record",
            format!("scene {scene_id} stage block carries no composition object"),
        );
        return verdict;
    };
    let parts = stage_part_index(stage);
    stage_architecture_rows(&mut verdict, scene_id, &parts);
    stage_rig_rows(&mut verdict, rig);
    stage_composition_rows(&mut verdict, scene_id, composition, &parts);
    verdict
}

/// Every declared part, keyed by its `table:part` reference —
/// the namespace placements and the light anchor cite.
pub(super) fn stage_part_index(stage: &Value) -> BTreeMap<String, &Value> {
    let mut index = BTreeMap::new();
    if let Some(tables) = stage.get("part_tables").and_then(Value::as_array) {
        for table in tables {
            let (Some(table_id), Some(parts)) = (
                stage_str(table, "table_id"),
                table.get("parts").and_then(Value::as_array),
            ) else {
                continue;
            };
            for part in parts {
                if let Some(part_id) = stage_str(part, "part_id") {
                    index.insert(format!("{table_id}:{part_id}"), part);
                }
            }
        }
    }
    index
}

/// The architecture rows: part completeness, the door
/// material conviction (C4), the scale law (C3), and the
/// architecture-to-figure ratio against its bar (S16).
pub(super) fn stage_architecture_rows(
    verdict: &mut StageVerdict,
    scene_id: &str,
    parts: &BTreeMap<String, &Value>,
) {
    let mut door_heights: Vec<i64> = Vec::new();
    let mut figure_heights: Vec<i64> = Vec::new();
    for (part_ref, part) in parts {
        match stage_str(part, "kind") {
            Some("door") => {
                if let Some(height) = stage_num(part, "height_units").filter(|h| *h > 0) {
                    door_heights.push(height);
                }
                // C4: a door's leaf or plaque is never the
                // UI's parchment — doors are architecture
                // (D-1659), not the Guide's furniture.
                for field in ["leaf", "plaque"] {
                    if stage_str(part, field) == Some("parchment") {
                        verdict.refuse(
                            "C4",
                            "stage_door_ui_material",
                            format!(
                                "scene {scene_id} door {part_ref} declares {field} \
                                 parchment — the UI material, not architecture"
                            ),
                        );
                    }
                }
            }
            Some("figure") => {
                if let Some(height) = stage_num(part, "height_units").filter(|h| *h > 0) {
                    figure_heights.push(height);
                }
            }
            _ => {}
        }
    }
    if door_heights.is_empty() || figure_heights.is_empty() {
        verdict.refuse(
            "PARTS",
            "stage_parts_incomplete",
            format!(
                "scene {scene_id} stage declares {} door heights and {} figure \
                 heights; the idiom's scale law needs both",
                door_heights.len(),
                figure_heights.len()
            ),
        );
        return;
    }
    let min_door = door_heights.iter().min().copied().unwrap_or(0);
    let max_figure = figure_heights.iter().max().copied().unwrap_or(0);
    // C3: one scale law — R3-S5 ran two and its figure stood
    // at 1.41x the door it walked through.
    if max_figure >= min_door {
        verdict.refuse(
            "C3",
            "stage_scale_contradiction",
            format!(
                "scene {scene_id} tallest figure stands {max_figure} units \
                 against the smallest door's {min_door} — figures stay below \
                 the architecture they move through"
            ),
        );
    }
    // S16: the cured room's own ratio, against the bar.
    let ratio_milli = min_door.saturating_mul(1_000) / max_figure;
    if ratio_milli < STAGE_RATIO_BAR_MILLI {
        verdict.flag_measured(
            "S16",
            "stage_ratio_below_bar",
            format!(
                "scene {scene_id} smallest door stands {min_door} units \
                 against the tallest figure's {max_figure}"
            ),
            ratio_milli,
            STAGE_RATIO_BAR_MILLI,
        );
    }
}

/// The rig rows: the ruled projection (C1) and the
/// full-room frame at rest scale (C2).
pub(super) fn stage_rig_rows(verdict: &mut StageVerdict, rig: &Value) {
    // C1: the convicted geometry was the elevation — the
    // floor read as a second wall. The ruled rig is
    // one-point perspective.
    if stage_str(rig, "projection") != Some("one-point") {
        verdict.refuse(
            "C1",
            "stage_projection_not_ruled",
            format!(
                "camera rig projection is {}; the ruled projection is one-point",
                stage_str(rig, "projection").unwrap_or("<missing>")
            ),
        );
    }
    // C2: R3-S5's rig cropped the room — scale 1080 milli
    // cut the doors at the frame edge. The cure frames the
    // whole room at rest scale.
    let scale = stage_num(rig, "scale_milli");
    if stage_str(rig, "framing") != Some("full-room") || scale != Some(STAGE_CAMERA_SCALE_MILLI) {
        verdict.refuse(
            "C2",
            "stage_camera_crops_room",
            format!(
                "camera rig frames {} at scale {} milli; the ruled rig frames \
                 the full room at {STAGE_CAMERA_SCALE_MILLI}",
                stage_str(rig, "framing").unwrap_or("<missing>"),
                scale.map_or_else(|| "<missing>".to_string(), |n| n.to_string())
            ),
        );
    }
}

/// The composition rows: the layered planes and the
/// figure's grounding (D-1658), the removed standing panel
/// (C7), reference integrity, the light rows (C5, C6, S15),
/// and the foreground-lip and Guide-plate bars (S17, S18).
pub(super) fn stage_composition_rows(
    verdict: &mut StageVerdict,
    scene_id: &str,
    composition: &Value,
    parts: &BTreeMap<String, &Value>,
) {
    let planes: Vec<&str> = composition
        .get("depth_planes")
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    stage_plane_rows(verdict, scene_id, &planes);
    // D-1658's core clause: the figure stands WITHIN the
    // ground band, never pasted before a backdrop.
    if stage_str(composition, "figure_grounding") != Some("within-ground-band") {
        verdict.refuse(
            "D-1658",
            "stage_figure_not_grounded",
            format!(
                "scene {scene_id} grounds its figures {}; the ruling is \
                 within-ground-band — the character stands within the place",
                stage_str(composition, "figure_grounding").unwrap_or("<missing>")
            ),
        );
    }
    // C7 / D-1672: the standing panel is removed; the Guide
    // is a pop-up the player summons.
    if stage_str(composition, "panel_form") != Some("guide-popup") {
        verdict.refuse(
            "C7",
            "stage_panel_form_removed",
            format!(
                "scene {scene_id} panel form is {}; the standing panel is \
                 removed (D-1672) — the Guide is a pop-up",
                stage_str(composition, "panel_form").unwrap_or("<missing>")
            ),
        );
    }
    stage_ref_rows(verdict, scene_id, composition, parts, &planes);
    stage_light_rows(verdict, scene_id, composition);
    // S17: D-1658 names a foreground lip overlapping the
    // frame's bottom; the cured room has none yet.
    if !planes.contains(&"foreground-lip") {
        verdict.flag(
            "S17",
            "stage_foreground_plane_missing",
            format!(
                "scene {scene_id} declares no foreground-lip plane; D-1658's \
                 layered place ends in a foreground lip over the frame"
            ),
        );
    }
    // S18: the Guide's plate meets the room's own standard —
    // dark, bracketed, serif — not the UI parchment.
    let plate = composition.get("guide_plate");
    let surface = plate.and_then(|p| stage_str(p, "surface"));
    let typeface = plate.and_then(|p| stage_str(p, "typeface"));
    if surface != Some("dark") || typeface != Some("serif-bracketed") {
        verdict.flag(
            "S18",
            "stage_guide_plate_below_bar",
            format!(
                "scene {scene_id} guide plate is {}/{}; the bar is a dark \
                 plate with bracketed serif rows",
                surface.unwrap_or("<missing>"),
                typeface.unwrap_or("<missing>")
            ),
        );
    }
}

/// D-1658's layered planes as a completeness row: a far
/// plane, a mid-ground, and the ground band, declared in
/// far-to-near order.
pub(super) fn stage_plane_rows(verdict: &mut StageVerdict, scene_id: &str, planes: &[&str]) {
    let has_far = planes.iter().any(|p| STAGE_FAR_PLANES.contains(p));
    let ordered = planes.windows(2).all(|pair| {
        let a = STAGE_PLANES.iter().position(|p| p == &pair[0]);
        let b = STAGE_PLANES.iter().position(|p| p == &pair[1]);
        matches!((a, b), (Some(a), Some(b)) if a < b)
    });
    if !has_far || !planes.contains(&"mid-ground") || !planes.contains(&"ground-band") || !ordered {
        verdict.refuse(
            "D-1658",
            "stage_planes_incomplete",
            format!(
                "scene {scene_id} depth planes [{}] do not layer a far plane, \
                 mid-ground, and the ground band in far-to-near order",
                planes.join(", ")
            ),
        );
    }
}

/// Reference integrity: every part the composition cites —
/// placements and the light anchor — resolves to a declared
/// part, and every placement's plane is a declared plane. A
/// dangling citation names the scene and the reference.
pub(super) fn stage_ref_rows(
    verdict: &mut StageVerdict,
    scene_id: &str,
    composition: &Value,
    parts: &BTreeMap<String, &Value>,
    planes: &[&str],
) {
    let mut cited: Vec<&str> = Vec::new();
    if let Some(light) = composition.get("light")
        && let Some(anchor) = stage_str(light, "anchor_ref")
    {
        cited.push(anchor);
    }
    if let Some(placements) = composition.get("placements").and_then(Value::as_array) {
        for placement in placements {
            if let Some(part_ref) = stage_str(placement, "part_ref") {
                cited.push(part_ref);
                if let Some(plane) = stage_str(placement, "plane")
                    && !planes.contains(&plane)
                {
                    verdict.refuse(
                        "REF",
                        "stage_dangling_ref",
                        format!(
                            "scene {scene_id} placement of {part_ref} names \
                                 depth plane {plane}, which the composition \
                                 does not declare"
                        ),
                    );
                }
            }
        }
    }
    for part_ref in cited {
        if !parts.contains_key(part_ref) {
            verdict.refuse(
                "REF",
                "stage_dangling_ref",
                format!(
                    "scene {scene_id} cites part {part_ref}, which no part \
                     table declares"
                ),
            );
        }
    }
}

/// The light rows: a declared source (C5), the centre off
/// the wall line (C6), the stone cap under the room key
/// (C5), and the one-grade bars (S15).
pub(super) fn stage_light_rows(verdict: &mut StageVerdict, scene_id: &str, composition: &Value) {
    let Some(light) = composition.get("light").filter(|v| v.is_object()) else {
        verdict.refuse(
            "C5",
            "stage_no_light_source",
            format!(
                "scene {scene_id} composition declares no light block — no \
                 light source at all"
            ),
        );
        return;
    };
    let sources = stage_num(light, "sources").unwrap_or(0);
    // C5: R3-S5's room had no light source; its figures were
    // not valued into any darkness.
    if sources <= 0 {
        verdict.refuse(
            "C5",
            "stage_no_light_source",
            format!(
                "scene {scene_id} declares {sources} light sources; the room \
                 must carry at least one"
            ),
        );
    }
    // C6: the camp centre glued to the wall line read as
    // furniture against a backdrop; the cure anchors it at
    // core depth, mid-floor.
    if stage_str(light, "anchor_depth") == Some("wall-foot") {
        verdict.refuse(
            "C6",
            "stage_centre_on_wall_line",
            format!(
                "scene {scene_id} light anchor sits at the wall foot; the \
                 centre belongs at core depth, mid-floor"
            ),
        );
    }
    if let Some(cap) = stage_num(light, "stone_cap_milli")
        && cap > STAGE_LIGHT_CAP_MAX_MILLI
    {
        verdict.refuse(
            "C5",
            "stage_light_overbright",
            format!(
                "scene {scene_id} stone light cap is {cap} milli, above \
                     the room key at {STAGE_LIGHT_CAP_MAX_MILLI} — the pool \
                     would outshine the room (the S4 halo)"
            ),
        );
    }
    // S15: one warm source in one grade is the cured floor,
    // not the bar — the reference carries several sources.
    if sources == 1 {
        verdict.flag(
            "S15",
            "stage_single_light_source",
            format!(
                "scene {scene_id} runs a single light source; the bar is \
                 several warm sources in one grade"
            ),
        );
    }
    if stage_str(light, "grade") != Some("one-warm-grade") {
        verdict.flag(
            "S15",
            "stage_grade_not_unified",
            format!(
                "scene {scene_id} light grade is {}; the bar is one warm \
                 grade across every source",
                stage_str(light, "grade").unwrap_or("<missing>")
            ),
        );
    }
    if let Some(mean) = composition
        .get("luminance_milli")
        .and_then(|l| stage_num(l, "mean"))
        && mean > STAGE_GRADE_MEAN_BAR_MILLI
    {
        verdict.flag_measured(
            "S15",
            "stage_grade_high_key",
            format!(
                "scene {scene_id} room mean luminance is document-bright \
                     against the reference dark"
            ),
            mean,
            STAGE_GRADE_MEAN_BAR_MILLI,
        );
    }
}
