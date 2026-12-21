//! Hierarchy matching (SPEC §2): exact path matches first, then a
//! unique-name fallback for nodes whose paths differ but whose names are
//! unambiguous on both sides.

use std::collections::{HashMap, HashSet};

use crate::model::{Avatar, NodeId};

/// Target node -> source node.
pub type Matches = HashMap<NodeId, NodeId>;

fn unique_names(avatar: &Avatar, unmatched: &HashSet<NodeId>) -> HashMap<String, NodeId> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for &id in unmatched {
        *counts.entry(avatar.node(id).name.as_str()).or_insert(0) += 1;
    }
    let mut out: HashMap<String, NodeId> = HashMap::new();
    for &id in unmatched {
        let name = avatar.node(id).name.as_str();
        if counts[name] == 1 {
            out.insert(name.to_string(), id);
        }
    }
    out
}

pub fn build_matches(source: &Avatar, target: &Avatar) -> Matches {
    let (_, source_index) = source.path_map();
    let (target_order, _) = target.path_map();

    let mut matches: Matches = HashMap::new();
    let mut matched_sources: HashSet<NodeId> = HashSet::new();

    // Pass 1: identical paths.
    for (path, target_id) in &target_order {
        if let Some(&source_id) = source_index.get(path) {
            matches.insert(*target_id, source_id);
            matched_sources.insert(source_id);
        }
    }

    // Pass 2: unique-name fallback among the still-unmatched.
    let source_unmatched: HashSet<NodeId> = source
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.is_some())
        .map(|(i, _)| i)
        .filter(|i| !matched_sources.contains(i))
        .collect();
    let target_unmatched: HashSet<NodeId> = target
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.is_some())
        .map(|(i, _)| i)
        .filter(|i| !matches.contains_key(i))
        .collect();

    let source_unique = unique_names(source, &source_unmatched);
    let target_unique = unique_names(target, &target_unmatched);
    for (name, target_id) in &target_unique {
        if let Some(&source_id) = source_unique.get(name) {
            matches.insert(*target_id, source_id);
        }
    }

    matches
}

/// Invert a target->source map. On collision the first entry in
/// iteration order wins; the transfer builds matches so collisions do
/// not occur (matching is injective by construction).
pub fn invert(matches: &Matches) -> HashMap<NodeId, NodeId> {
    let mut out: HashMap<NodeId, NodeId> = HashMap::new();
    for (&target, &source) in matches {
        out.entry(source).or_insert(target);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Node;

    fn avatar(spec: &[(&str, &str)]) -> Avatar {
        // (parent path, name); parent path "" = root for the first entry.
        let mut av = Avatar::new("A", "Root");
        let mut by_path: HashMap<String, NodeId> = HashMap::new();
        by_path.insert(String::new(), av.root);
        for (parent_path, name) in spec {
            let parent = by_path[*parent_path];
            let id = av.add_node(parent, Node::new(name));
            let path = if parent_path.is_empty() {
                name.to_string()
            } else {
                format!("{parent_path}/{name}")
            };
            by_path.insert(path, id);
        }
        av
    }

    #[test]
    fn path_match_and_unique_name_fallback() {
        let source = avatar(&[("", "Armature"), ("Armature", "Hips"), ("Armature", "Tail")]);
        let target = avatar(&[("", "Rig"), ("Rig", "Hips"), ("Rig/Hips", "Tail")]);
        let matches = build_matches(&source, &target);
        let (_, s_idx) = source.path_map();
        let (_, t_idx) = target.path_map();
        // Root matches root by the empty path.
        assert_eq!(matches[&target.root], source.root);
        // "Hips" sits at different paths but is unique on both sides.
        assert_eq!(matches[&t_idx["Rig/Hips"]], s_idx["Armature/Hips"]);
        // "Tail" likewise.
        assert_eq!(matches[&t_idx["Rig/Hips/Tail"]], s_idx["Armature/Tail"]);
        // "Armature"/"Rig" are unique but have no counterpart name.
        assert!(!matches.contains_key(&t_idx["Rig"]));
    }

    #[test]
    fn ambiguous_names_never_fallback_match() {
        // Two unmatched sources named "Dup": the fallback must refuse.
        let source = avatar(&[("", "A"), ("", "B"), ("A", "Dup"), ("B", "Dup")]);
        let target = avatar(&[("", "C"), ("C", "Dup")]);
        let matches = build_matches(&source, &target);
        let (_, t_idx) = target.path_map();
        assert!(!matches.contains_key(&t_idx["C/Dup"]));
    }
}
