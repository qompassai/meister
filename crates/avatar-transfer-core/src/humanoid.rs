//! Humanoid rig autofix (SPEC §10) and armature scale diagnosis (§11).

use std::collections::{HashMap, HashSet};

use crate::model::{Avatar, NodeId};

/// One humanoid mapping entry: a human bone name, the skeleton bone it
/// binds to, and the joint limits (min xyz, max xyz), carried opaquely.
#[derive(Clone, Debug, PartialEq)]
pub struct HumanEntry {
    pub human_name: String,
    pub bone_name: String,
    pub limit: [[f32; 3]; 2],
}

impl HumanEntry {
    pub fn new(human_name: &str, bone_name: &str) -> Self {
        Self {
            human_name: human_name.to_string(),
            bone_name: bone_name.to_string(),
            limit: [[-180.0; 3], [180.0; 3]],
        }
    }
}

/// Keep only letters and digits, lowercased.
pub fn normalize_bone_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// How canonical a source mapping entry looks: exact normalized equality
/// of human name and bone name scores 100, containment either way 50,
/// anything else 1, and an empty side scores 0.
pub fn mapping_score(human_name: &str, bone_name: &str) -> i32 {
    let h = normalize_bone_name(human_name);
    let b = normalize_bone_name(bone_name);
    if h.is_empty() || b.is_empty() {
        return 0;
    }
    if h == b {
        return 100;
    }
    if b.contains(&h) || h.contains(&b) {
        return 50;
    }
    1
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutofixResult {
    pub mapping: Vec<HumanEntry>,
    /// Human names of entries that could not be placed, in the order
    /// they were processed (the specification logs a warning per skip).
    pub skipped: Vec<String>,
}

/// Build a valid humanoid mapping for the target skeleton from the
/// source mapping, falling back to the target's automatic mapping.
/// Source entries are processed in descending score order (stable for
/// ties); each target bone is claimed at most once.
pub fn build_valid_human_mapping(
    source_mapping: &[HumanEntry],
    automatic_target_mapping: &[HumanEntry],
    target_skeleton: &HashSet<String>,
) -> AutofixResult {
    let automatic: HashMap<&str, &HumanEntry> = {
        let mut map: HashMap<&str, &HumanEntry> = HashMap::new();
        for entry in automatic_target_mapping {
            if !entry.human_name.is_empty() {
                map.entry(entry.human_name.as_str()).or_insert(entry);
            }
        }
        map
    };

    let mut ordered: Vec<&HumanEntry> = source_mapping
        .iter()
        .filter(|e| !e.human_name.is_empty())
        .collect();
    // Stable sort: ties keep source order.
    ordered.sort_by_key(|e| -mapping_score(&e.human_name, &e.bone_name));

    let mut claimed: HashSet<&str> = HashSet::new();
    let mut mapping: Vec<HumanEntry> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for entry in ordered {
        let own_usable = !entry.bone_name.is_empty()
            && target_skeleton.contains(&entry.bone_name)
            && !claimed.contains(entry.bone_name.as_str());
        let bone_name: Option<&str> = if own_usable {
            Some(entry.bone_name.as_str())
        } else {
            match automatic.get(entry.human_name.as_str()) {
                Some(auto)
                    if !auto.bone_name.is_empty()
                        && target_skeleton.contains(&auto.bone_name)
                        && !claimed.contains(auto.bone_name.as_str()) =>
                {
                    Some(auto.bone_name.as_str())
                }
                _ => None,
            }
        };
        match bone_name {
            Some(bone) => {
                claimed.insert(bone);
                mapping.push(HumanEntry {
                    human_name: entry.human_name.clone(),
                    bone_name: bone.to_string(),
                    limit: entry.limit,
                });
            }
            None => skipped.push(entry.human_name.clone()),
        }
    }

    AutofixResult { mapping, skipped }
}

/// The armature of an avatar: starting from the first skinned
/// renderer's root bone, walk up until the node's parent is the root.
pub fn find_armature(avatar: &Avatar) -> Option<NodeId> {
    let (_, comp) = avatar.first_skinned_renderer()?;
    let mut current = comp.root_bone?;
    loop {
        let parent = avatar.node(current).parent?;
        if parent == avatar.root {
            return Some(current);
        }
        current = parent;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleDiagnosis {
    pub source_scale_x: f32,
    pub target_scale_x: f32,
    pub ratio: f32,
}

/// SPEC §11: flag the pair when the armature |scale.x| ratio is >= 10.
pub fn armature_scale_diagnosis(source: &Avatar, target: &Avatar) -> Option<ScaleDiagnosis> {
    let source_arm = find_armature(source)?;
    let target_arm = find_armature(target)?;
    let sx = source.node(source_arm).scale[0];
    let tx = target.node(target_arm).scale[0];
    if sx == 0.0 || tx == 0.0 {
        return None;
    }
    let ratio = sx.abs().max(tx.abs()) / sx.abs().min(tx.abs());
    if ratio < 10.0 {
        return None;
    }
    Some(ScaleDiagnosis {
        source_scale_x: sx,
        target_scale_x: tx,
        ratio,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_strips_and_lowercases() {
        assert_eq!(
            normalize_bone_name("mixamorig:Left_Arm "),
            "mixamorigleftarm"
        );
        assert_eq!(normalize_bone_name("Hips"), "hips");
        assert_eq!(normalize_bone_name(""), "");
        assert_eq!(normalize_bone_name("---"), "");
    }

    #[test]
    fn scores_follow_the_spec_ladder() {
        assert_eq!(mapping_score("Left Arm", "left_arm"), 100);
        assert_eq!(mapping_score("Head", "HeadTop"), 50);
        assert_eq!(mapping_score("HeadTop", "Head"), 50);
        assert_eq!(mapping_score("Hips", "Spine"), 1);
        assert_eq!(mapping_score("", "Hips"), 0);
        assert_eq!(mapping_score("Hips", ""), 0);
        assert_eq!(mapping_score("---", "Hips"), 0);
    }

    #[test]
    fn mapping_claims_falls_back_and_skips() {
        let source = vec![
            HumanEntry::new("Hips", "Hips"),    // 100, claims Hips
            HumanEntry::new("Spine", "Spine"),  // 100, claims Spine
            HumanEntry::new("Head", "HeadTop"), // 50, claims HeadTop
            HumanEntry::new("Chest", "Spine"),  // 1, Spine claimed -> automatic
            HumanEntry::new("LeftEye", "EyeL"), // 1, neither side exists -> skip
            HumanEntry::new("RightEye", ""),    // 0, rescued by automatic
        ];
        let automatic = vec![
            HumanEntry::new("Chest", "UpperChest"),
            HumanEntry::new("LeftEye", "Eye_L"),
            HumanEntry::new("RightEye", "EyeR"),
        ];
        let skeleton: HashSet<String> = ["Hips", "Spine", "UpperChest", "HeadTop", "EyeR"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let result = build_valid_human_mapping(&source, &automatic, &skeleton);
        let pairs: Vec<(&str, &str)> = result
            .mapping
            .iter()
            .map(|e| (e.human_name.as_str(), e.bone_name.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("Hips", "Hips"),
                ("Spine", "Spine"),
                ("Head", "HeadTop"),
                ("Chest", "UpperChest"),
                ("RightEye", "EyeR"),
            ]
        );
        assert_eq!(result.skipped, vec!["LeftEye".to_string()]);
    }

    #[test]
    fn claimed_bone_is_never_reused() {
        // Both entries name the same bone; the higher score wins it and
        // the loser has no automatic fallback, so it is skipped.
        let source = vec![
            HumanEntry::new("Spine", "Spine"),      // 100
            HumanEntry::new("LowerSpine", "Spine"), // "lowerspine" contains "spine" -> 50
        ];
        let skeleton: HashSet<String> = ["Spine".to_string()].into_iter().collect();
        let result = build_valid_human_mapping(&source, &[], &skeleton);
        assert_eq!(result.mapping.len(), 1);
        assert_eq!(result.mapping[0].human_name, "Spine");
        assert_eq!(result.skipped, vec!["LowerSpine".to_string()]);
    }
}
