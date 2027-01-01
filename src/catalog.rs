//! The tool catalog: the full Meister surface as typed seams.
//!
//! Derived from README §"Tool groups" — ten groups mirroring the
//! maker surface's shape, re-homed to the SFW lane — plus the one
//! live tool, `meister_lane_check`. Every tool is born with a
//! complete input schema (explicit `properties`, always), an
//! output schema for its success shape, and behaviour annotations.
//! Handlers are seams until their rung lands (README §"The path to
//! 1.0"); the seam error names the rung that makes the tool real.
//! Rung 1 landed the Group 1–2 handlers (see `store`); the seam
//! count shrinks rung by rung.
//!
//! Honesty contract (dual-usability census M1, 2026-12-01): a
//! seam is never indistinguishable from a real tool. Every spec
//! carries a `seam` flag; a seam tool's served definition carries
//! `_meta: {"seam": true, "rung": N}` so any client can see the
//! state of the surface without calling it. The flag clears per
//! tool as that tool's handler becomes real, and a catalog test
//! pins the exact seam set so the marker cannot drift from the
//! dispatch reality it describes. The last twelve seams (Groups
//! 6, 8, 9, 10) became real the same day; the pinned set is now
//! empty and the contract stands guard over any future seam.
//!
//! Record-carrying tools take an `envelope` argument — the lane
//! stamp of the record they carry (`record_id`, `origin_lane`,
//! `content_label`, `evidence`). The envelope's `content_label` is
//! deliberately NOT an enum in the schema: the lane gate, not the
//! schema validator, owns classification, so a bad label reaches
//! the gate and is refused with a typed lane code instead of
//! failing as a protocol error.

use std::sync::Arc;

use rmcp::model::{MetaObject, Tool, ToolAnnotations};
use serde_json::{Map, Value, json};

/// One catalog entry: everything dispatch and discovery need.
pub struct ToolSpec {
    /// Wire name (`meister_*`).
    pub name: &'static str,
    /// README tool group (1–10); 0 for the cross-cutting lane tool.
    pub group: u8,
    /// The rung that makes this tool real (0 = live at birth).
    pub rung: u8,
    /// True when the tool's input carries a record envelope and the
    /// lane gate runs before the handler.
    pub record_carrying: bool,
    /// True while the tool is a typed seam: dispatch answers the
    /// `not_implemented` seam error and the served definition
    /// carries the `_meta` seam marker (see the module docs).
    /// Cleared per tool as its handler becomes real.
    pub seam: bool,
    /// The base profiles that carry this tool (see `PROFILES`):
    /// never empty, never a bundle, never `full`. Double entry with
    /// `PROFILES`; `check_profiles` holds the two in agreement.
    pub profiles: &'static [&'static str],
    /// One-line description, as served.
    pub description: &'static str,
    /// Complete input schema (object with explicit `properties`).
    pub input: Value,
    /// Output schema for the success shape.
    pub output: Value,
    /// Behaviour annotations, from birth.
    pub annotations: ToolAnnotations,
}

fn s() -> Value {
    json!({"type": "string"})
}

fn s_enum(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}

fn integer() -> Value {
    json!({"type": "integer"})
}

fn boolean() -> Value {
    json!({"type": "boolean"})
}

fn arr(items: Value) -> Value {
    json!({"type": "array", "items": items})
}

fn free_obj() -> Value {
    json!({"type": "object"})
}

/// Build an object schema from (name, schema) pairs and the names
/// of the required ones.
fn obj_schema(props: &[(&str, Value)], required: &[&str]) -> Value {
    let mut map = Map::new();
    for (name, schema) in props {
        map.insert((*name).to_string(), schema.clone());
    }
    let mut schema = json!({"type": "object", "properties": Value::Object(map)});
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

/// The lane-stamp envelope schema shared by every record-carrying
/// tool. See the module docs for why `content_label` is a plain
/// string here.
fn envelope_schema() -> Value {
    obj_schema(
        &[
            ("record_id", json!({"type": "string", "minLength": 1})),
            ("origin_lane", s()),
            ("content_label", s()),
            ("evidence", s()),
        ],
        &["record_id", "origin_lane", "content_label", "evidence"],
    )
}

/// Input schema for a record-carrying tool: the envelope plus the
/// tool's own required/optional properties.
fn record_input(props: &[(&str, Value)], required: &[&str]) -> Value {
    let mut all: Vec<(&str, Value)> = vec![("envelope", envelope_schema())];
    all.extend_from_slice(props);
    let mut req: Vec<&str> = vec!["envelope"];
    req.extend_from_slice(required);
    obj_schema(&all, &req)
}

/// Input schema for a read tool (no record carried, no gate).
fn read_input(props: &[(&str, Value)], required: &[&str]) -> Value {
    obj_schema(props, required)
}

/// Output schema: an object with the named properties, all required
/// unless the caller says otherwise by construction.
fn out_schema(props: &[(&str, Value)]) -> Value {
    let required: Vec<&str> = props.iter().map(|(name, _)| *name).collect();
    obj_schema(props, &required)
}

fn read_ann() -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(true)
        .destructive(false)
        .idempotent(true)
        .open_world(false)
}

fn read_open_ann() -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(true)
        .destructive(false)
        .idempotent(true)
        .open_world(true)
}

fn write_ann() -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(false)
        .destructive(false)
        .idempotent(false)
        .open_world(false)
}

/// The thirteen genre category slugs (README §"Genre categories").
const GENRE_PACKS: &[&str] = &[
    "action",
    "adventure",
    "educational",
    "fighting",
    "narrative",
    "platformer",
    "puzzle",
    "rhythm",
    "roguelike",
    "role_playing",
    "shooter",
    "simulation",
    "strategy",
];

// ---- Surface profiles (EFLO-02) ----
//
// The catalog is served in profiles so a session loads the tools its
// task triggers, not the whole surface (COMPLIANCE.md §3, EFLO.md).
// Deterministic config decides what CAN load; a profile grants no
// authority — the lane gate and the handlers still decide what is
// permitted.

pub const PROFILE_CORE: &str = "core";
pub const PROFILE_CANON: &str = "canon";
pub const PROFILE_SYSTEMS: &str = "systems";
pub const PROFILE_TABLES: &str = "tables";
pub const PROFILE_NARRATIVE: &str = "narrative";
pub const PROFILE_ASSETS: &str = "assets";
pub const PROFILE_QA: &str = "qa";
pub const PROFILE_RELEASE: &str = "release";
pub const PROFILE_UIREF: &str = "uiref";
pub const PROFILE_NIFLHEIM_FLOOR: &str = "niflheim-floor";
pub const PROFILE_FULL: &str = "full";

/// How a profile's served set is declared.
pub enum ProfileKind {
    /// The `core` tools plus the profile's own `tools`. `core` itself
    /// is the base profile whose own tools are the core tools.
    Base { tools: &'static [&'static str] },
    /// The union of the named base profiles. A bundle never names
    /// `release` (credential-adjacent, opt-in only), another bundle,
    /// or `full`.
    Bundle { members: &'static [&'static str] },
    /// Every catalog tool. For conformance and audit only.
    Full,
}

/// One declared surface profile.
pub struct Profile {
    /// The value `MEISTER_PROFILE` selects it by.
    pub name: &'static str,
    pub kind: ProfileKind,
}

/// The declared profiles, in serving order: `core` first (the
/// default), `full` last. Membership is the plan of record's
/// (docs/PATH-TO-1.0.md §5, EFLO-02) over the tools that exist.
/// The Group 11 tool names, in catalog order (the `uiref`
/// profile's own tools; the core four ride along by profile law).
const UIREF_TOOLS: &[&str] = &[
    "meister_uiref_list_types",
    "meister_uiref_search_sets",
    "meister_uiref_search_screens",
    "meister_uiref_get_set",
    "meister_uiref_get_screen",
    "meister_uiref_enrol_set",
];

pub const PROFILES: &[Profile] = &[
    // Four tools, all read-only.
    Profile {
        name: PROFILE_CORE,
        kind: ProfileKind::Base {
            tools: &[
                "meister_lane_check",
                "meister_project_list",
                "meister_project_inspect",
                "meister_canon_check",
            ],
        },
    },
    Profile {
        name: PROFILE_CANON,
        kind: ProfileKind::Base {
            tools: &[
                "meister_project_create",
                "meister_cast_add",
                "meister_cast_lock",
            ],
        },
    },
    // Group 3 plus `meister_level_compose` (its structural half
    // lands with the systems rung).
    Profile {
        name: PROFILE_SYSTEMS,
        kind: ProfileKind::Base {
            tools: &[
                "meister_scene_define",
                "meister_system_define",
                "meister_scene_validate",
                "meister_scene_timing_get",
                "meister_level_compose",
                "meister_production_create",
                "meister_production_branch_submit",
                "meister_production_review",
                "meister_production_resume",
                "meister_production_compare",
                "meister_production_fit_review",
                "meister_shotplan_create",
                "meister_shotplan_shots_set",
                "meister_shotplan_step_advance",
                "meister_shotplan_review",
            ],
        },
    },
    // The data-table layer (Group 3's tables tools), split out of
    // `systems` by Owner ruling 2026-12-06: with them, `systems`
    // measured 2,709 EFLO tokens, 209 over the 2,500 budget.
    Profile {
        name: PROFILE_TABLES,
        kind: ProfileKind::Base {
            tools: &[
                "meister_tables_define",
                "meister_tables_validate",
                "meister_tables_export",
            ],
        },
    },
    // Groups 4–5 except `meister_level_compose`. The Rung 3 freeze
    // and emit tools join this profile when they exist.
    Profile {
        name: PROFILE_NARRATIVE,
        kind: ProfileKind::Base {
            tools: &[
                "meister_dialogue_author",
                "meister_dialogue_get",
                "meister_persona_define",
                "meister_persona_bake",
                "meister_dialogue_import_ink",
                "meister_reaction_set",
                "meister_story_define",
                "meister_playtest_generate",
                "meister_verdict_record",
                "meister_emit",
            ],
        },
    },
    // Group 7.
    Profile {
        name: PROFILE_ASSETS,
        kind: ProfileKind::Base {
            tools: &[
                "meister_asset_intake",
                "meister_asset_route",
                "meister_asset_chain_get",
                "meister_avatar_transfer",
                "meister_osf_decode",
                "meister_rig_validate",
                "meister_rig_describe",
                "meister_rig_measure_layers",
                "meister_rig_auto_from_layers",
                "meister_rig_render_poses",
                "meister_rig_probe",
                "meister_map_register",
                "meister_map_get",
                "meister_map_check",
                "meister_map_export",
                "meister_map_autotile",
                "meister_map_extract",
                "meister_sprite_register",
                "meister_turn_replay",
                "meister_commentary_run",
                "meister_sprite_get",
            ],
        },
    },
    // Groups 6 and 8.
    Profile {
        name: PROFILE_QA,
        kind: ProfileKind::Base {
            tools: &[
                "meister_rating_record",
                "meister_accessibility_check",
                "meister_content_summary",
                "meister_playtest_define",
                "meister_replay_check",
                "meister_defect_record",
            ],
        },
    },
    // Groups 9–10. Never in a bundle: credential-adjacent, opt-in.
    Profile {
        name: PROFILE_RELEASE,
        kind: ProfileKind::Base {
            tools: &[
                "meister_channel_list",
                "meister_release_prepare",
                "meister_preflight_run",
                "meister_account_register",
                "meister_account_inspect",
                "meister_account_verify",
            ],
        },
    },
    // Group 11. Opt-in like release: a reference corpus is
    // loaded by the sessions that design against it.
    Profile {
        name: PROFILE_UIREF,
        kind: ProfileKind::Base {
            tools: &UIREF_TOOLS,
        },
    },
    Profile {
        name: PROFILE_NIFLHEIM_FLOOR,
        kind: ProfileKind::Bundle {
            members: &[PROFILE_CORE, PROFILE_SYSTEMS, PROFILE_NARRATIVE],
        },
    },
    Profile {
        name: PROFILE_FULL,
        kind: ProfileKind::Full,
    },
];

/// The environment variable that selects the served profile at
/// launch (COMPLIANCE.md §7).
pub const ENV_PROFILE: &str = "MEISTER_PROFILE";

/// The profile served when `MEISTER_PROFILE` is unset.
pub const DEFAULT_PROFILE: &str = PROFILE_CORE;

impl Profile {
    /// True when this profile serves `spec`. Every profile serves
    /// the core tools; `full` serves everything.
    pub fn serves(&self, spec: &ToolSpec) -> bool {
        let carried_by = |base: &&str| spec.profiles.contains(base);
        match self.kind {
            ProfileKind::Full => true,
            ProfileKind::Base { .. } => carried_by(&PROFILE_CORE) || carried_by(&self.name),
            ProfileKind::Bundle { members } => {
                carried_by(&PROFILE_CORE) || members.iter().any(carried_by)
            }
        }
    }
}

/// Look up one declared profile by name. Exact match only.
pub fn profile_named(name: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|profile| profile.name == name)
}

/// Resolve the launch profile from the raw `MEISTER_PROFILE` value:
/// unset selects the default; a set value must name a declared
/// profile exactly. Anything else — empty, mis-cased, padded, a
/// list, not UTF-8 — is an error carrying the value as given; the
/// caller refuses to start. There is no fallback.
pub fn select_profile(raw: Option<&std::ffi::OsStr>) -> Result<&'static Profile, String> {
    let Some(raw) = raw else {
        return Ok(profile_named(DEFAULT_PROFILE).expect("the default profile is declared"));
    };
    raw.to_str()
        .and_then(profile_named)
        .ok_or_else(|| raw.to_string_lossy().into_owned())
}

/// The profiles a client can launch to reach `spec`, in declared
/// order. `full` is left out: it carries every tool by definition
/// and is for conformance and audit only, so it is never the
/// answer to "where does this tool live".
pub fn carrying_profiles(spec: &ToolSpec) -> Vec<&'static str> {
    PROFILES
        .iter()
        .filter(|profile| !matches!(profile.kind, ProfileKind::Full) && profile.serves(spec))
        .map(|profile| profile.name)
        .collect()
}

/// A profile declaration the catalog refuses to serve under.
#[derive(Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// `core` (a base profile) or `full` is not declared as such.
    MissingProfile(&'static str),
    DuplicateProfile(String),
    /// A base profile names a tool the catalog does not hold.
    UnknownTool {
        profile: String,
        tool: String,
    },
    /// A tool carried by no base profile.
    ToolWithoutProfile(String),
    /// A tool's `profiles` names something that is not a declared
    /// base profile.
    UnknownProfile {
        tool: String,
        profile: String,
    },
    /// A tool's `profiles` and `PROFILES` disagree on who carries it.
    MembershipMismatch {
        tool: String,
    },
    BundleCarriesRelease(String),
    /// A bundle member that is not a declared base profile.
    BundleMemberNotBase {
        bundle: String,
        member: String,
    },
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingProfile(name) => write!(f, "profile {name} is not declared"),
            Self::DuplicateProfile(name) => write!(f, "profile {name} is declared twice"),
            Self::UnknownTool { profile, tool } => {
                write!(f, "profile {profile} names unknown tool {tool}")
            }
            Self::ToolWithoutProfile(tool) => write!(f, "tool {tool} is in no profile"),
            Self::UnknownProfile { tool, profile } => {
                write!(f, "tool {tool} names undeclared base profile {profile}")
            }
            Self::MembershipMismatch { tool } => write!(
                f,
                "tool {tool}: its profiles and the profile declarations disagree"
            ),
            Self::BundleCarriesRelease(bundle) => {
                write!(f, "bundle {bundle} carries {PROFILE_RELEASE}")
            }
            Self::BundleMemberNotBase { bundle, member } => {
                write!(f, "bundle {bundle} names {member}, not a base profile")
            }
        }
    }
}

/// The own tools of the base profile `name`, if one is declared.
fn base_tools(profiles: &[Profile], name: &str) -> Option<&'static [&'static str]> {
    profiles.iter().find_map(|p| match p.kind {
        ProfileKind::Base { tools } if p.name == name => Some(tools),
        _ => None,
    })
}

/// Check a profile declaration against a tool list of
/// (name, profiles) pairs. The first violation is returned.
///
/// Laws: `core` is a base profile and `full` is the full profile;
/// profile names are unique; a base profile names only catalog
/// tools; a bundle names only base profiles and never `release`;
/// every tool is carried by at least one base profile; and the two
/// entries of the double entry — each tool's `profiles` and the
/// base profiles naming it — are the same set.
pub fn check_profiles(tools: &[(&str, &[&str])], profiles: &[Profile]) -> Result<(), ProfileError> {
    if base_tools(profiles, PROFILE_CORE).is_none() {
        return Err(ProfileError::MissingProfile(PROFILE_CORE));
    }
    if !profiles
        .iter()
        .any(|p| p.name == PROFILE_FULL && matches!(p.kind, ProfileKind::Full))
    {
        return Err(ProfileError::MissingProfile(PROFILE_FULL));
    }
    for (index, profile) in profiles.iter().enumerate() {
        if profiles[..index].iter().any(|p| p.name == profile.name) {
            return Err(ProfileError::DuplicateProfile(profile.name.to_string()));
        }
        match profile.kind {
            ProfileKind::Base { tools: own } => {
                for tool in own {
                    if !tools.iter().any(|(name, _)| name == tool) {
                        return Err(ProfileError::UnknownTool {
                            profile: profile.name.to_string(),
                            tool: (*tool).to_string(),
                        });
                    }
                }
            }
            ProfileKind::Bundle { members } => {
                for member in members {
                    if *member == PROFILE_RELEASE {
                        return Err(ProfileError::BundleCarriesRelease(profile.name.to_string()));
                    }
                    if base_tools(profiles, member).is_none() {
                        return Err(ProfileError::BundleMemberNotBase {
                            bundle: profile.name.to_string(),
                            member: (*member).to_string(),
                        });
                    }
                }
            }
            ProfileKind::Full => {}
        }
    }
    for (tool, tagged) in tools {
        if tagged.is_empty() {
            return Err(ProfileError::ToolWithoutProfile((*tool).to_string()));
        }
        for tag in *tagged {
            if base_tools(profiles, tag).is_none() {
                return Err(ProfileError::UnknownProfile {
                    tool: (*tool).to_string(),
                    profile: (*tag).to_string(),
                });
            }
        }
        // Double entry: the base profiles naming this tool are
        // exactly the tool's own `profiles`.
        let declared = profiles.iter().filter(|p| match p.kind {
            ProfileKind::Base { tools: own } => own.contains(tool),
            _ => false,
        });
        let mut declared_count = 0usize;
        for profile in declared {
            declared_count += 1;
            if !tagged.contains(&profile.name) {
                return Err(ProfileError::MembershipMismatch {
                    tool: (*tool).to_string(),
                });
            }
        }
        if declared_count != tagged.len() {
            return Err(ProfileError::MembershipMismatch {
                tool: (*tool).to_string(),
            });
        }
    }
    Ok(())
}

/// Check the shipped declaration: `PROFILES` against `specs()`.
/// Run at startup, before anything is served.
pub fn check_declared_profiles() -> Result<(), ProfileError> {
    let all = specs();
    let tools: Vec<(&str, &[&str])> = all.iter().map(|s| (s.name, s.profiles)).collect();
    check_profiles(&tools, PROFILES)
}

/// The full catalog, in group order. Count: 74 tools (73 group
/// tools + the live lane check). The >25 count carries its written
/// reason in COMPLIANCE.md (Tiger Style MCP Rule 1).
pub fn specs() -> Vec<ToolSpec> {
    vec![
        // ---- Group 1: Project scaffolding (Rung 1) ----
        ToolSpec {
            name: "meister_project_create",
            seam: false,
            group: 1,
            rung: 1,
            record_carrying: true,
            profiles: &[PROFILE_CANON],
            description: "Create a Qompass game project with estate conventions and its genre pipeline pack selected at birth.",
            input: record_input(
                &[
                    ("name", s()),
                    (
                        "engine",
                        s_enum(&["bevy", "godot", "renpy", "unity", "unreal"]),
                    ),
                    ("genre_pack", s_enum(GENRE_PACKS)),
                    ("project_id", s()),
                    ("secondary_genre_packs", arr(s_enum(GENRE_PACKS))),
                    ("canon", arr(free_obj())),
                    ("genesis", free_obj()),
                ],
                &["name", "engine", "genre_pack"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("engine", s()),
                ("genre_pack", s()),
                ("secondary_genre_packs", arr(s())),
                ("canon_fact_count", integer()),
                ("status", s()),
                ("project_path", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_project_inspect",
            seam: false,
            group: 1,
            rung: 1,
            record_carrying: false,
            profiles: &[PROFILE_CORE],
            description: "Inspect one project record: engine shell, metadata, lane stamps, and cast and canon counts computed from the record set.",
            input: read_input(&[("project_id", s())], &["project_id"]),
            output: out_schema(&[
                ("project_id", s()),
                ("name", s()),
                ("engine", s()),
                ("genre_pack", s()),
                ("secondary_genre_packs", arr(s())),
                ("origin_lane", s()),
                ("content_label", s()),
                ("status", s()),
                ("cast_count", integer()),
                ("canon_fact_count", integer()),
                ("genesis", free_obj()),
                ("project_path", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_project_list",
            seam: false,
            group: 1,
            rung: 1,
            record_carrying: false,
            profiles: &[PROFILE_CORE],
            description: "List projects, bounded: limit defaults to 25, maximum 100, with a continuation cursor.",
            input: read_input(
                &[
                    (
                        "limit",
                        json!({"type": "integer", "minimum": 1, "maximum": 100, "default": 25}),
                    ),
                    ("cursor", s()),
                ],
                &[],
            ),
            output: out_schema(&[
                ("projects", arr(free_obj())),
                ("count", integer()),
                ("next_cursor", json!({"type": ["string", "null"]})),
            ]),
            annotations: read_ann(),
        },
        // ---- Group 2: Cast and canon (Rung 1) ----
        ToolSpec {
            name: "meister_cast_add",
            seam: false,
            group: 2,
            rung: 1,
            record_carrying: true,
            profiles: &[PROFILE_CANON],
            description: "Add a character identity record to a project's cast, born candidate and lane-stamped.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("character_id", s()),
                    ("identity", free_obj()),
                ],
                &["project_id", "character_id", "identity"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("character_id", s()),
                ("status", s()),
                ("governing_reference_count", integer()),
                ("record_path", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_cast_lock",
            seam: false,
            group: 2,
            rung: 1,
            record_carrying: true,
            profiles: &[PROFILE_CANON],
            description: "Identity-lock a character at intake: silhouette, palette, face and body proportions, thumbnail recognisability. A hard gate before any detail work.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("character_id", s()),
                    ("lock", free_obj()),
                ],
                &["project_id", "character_id", "lock"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("character_id", s()),
                ("locked", boolean()),
                ("lock_hash", s()),
                ("record_path", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_canon_check",
            seam: false,
            group: 2,
            rung: 1,
            record_carrying: false,
            profiles: &[PROFILE_CORE],
            description: "Run the canon census over a project: every claim recomputed from its source artifact and SHA-256 (D-713); any unverified claim fails the census closed with the full census in the error body. The census records the state_hash it ran against; pass an earlier census's hash as prior_state_hash and a project that has changed since answers census_stale. Declares no visual PASS; the Owner's eye is the verdict.",
            input: read_input(
                &[
                    ("project_id", s()),
                    (
                        "prior_state_hash",
                        json!({"type": "string", "pattern": "^[0-9a-f]{64}$"}),
                    ),
                ],
                &["project_id"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("state_hash", s()),
                ("stale", boolean()),
                ("checked", integer()),
                ("unverified", integer()),
                ("verdict", s()),
                ("counts", free_obj()),
                ("checks", arr(free_obj())),
                ("failures", arr(s())),
            ]),
            annotations: read_ann(),
        },
        // ---- Group 3: Scenes and systems authoring (Rung 2) ----
        ToolSpec {
            name: "meister_scene_define",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Define a scene graph record: nodes, dialogue links, and composition for one scene. An optional stage block carries the STAGE scene idiom (part tables, camera rig, room composition) whose verdict scene_validate returns. An optional timing_reference block binds an audio file by path + SHA-256 with a named marker map (dialogue, beat, cue at millisecond offsets) as scene metadata (TIMING-01): the reference is metadata only — no audio is decoded or played — and scene_validate verifies it.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("scene_id", s()),
                    ("graph", free_obj()),
                    ("stage", free_obj()),
                    ("timing_reference", free_obj()),
                ],
                &["project_id", "scene_id", "graph"],
            ),
            output: out_schema(&[("scene_id", s()), ("status", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_system_define",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Define a game-systems record: schedule, flags, progression DAG, economy, state machine, minigame, a style-canon/1 document (kind style_canon; the spec is the canon, validated fail-closed under the SC1 loader law, freeze included), or a param-inject/1 drive profile (kind param_inject; capabilities, custom parameters and seed injections, validated with the spec's named refusals), or an estate-faceparams/1 extended take (kind faceparams_take; the spec is {take: JSONL text} — header groups, per-frame p/g values and gesture events validated against the spec of record, refusals named), as a validated bounded record. Kind pack carries a record of pack_kind, a kind the project's selected genre packs declare.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("system_id", s()),
                    (
                        "kind",
                        s_enum(&[
                            "schedule",
                            "flags",
                            "progression_dag",
                            "economy",
                            "state_machine",
                            "minigame",
                            "style_canon",
                            "param_inject",
                            "faceparams_take",
                            "pack",
                        ]),
                    ),
                    ("pack_kind", s()),
                    ("spec", free_obj()),
                ],
                &["project_id", "system_id", "kind", "spec"],
            ),
            output: out_schema(&[("system_id", s()), ("kind", s()), ("status", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_scene_validate",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: false,
            profiles: &[PROFILE_SYSTEMS],
            description: "Validate an authored scene record: malformed shapes are typed refusals, never crashes. A record carrying a stage block also earns the STAGE embeddedness verdict: refusal codes merge into refusals, and every stage finding lands in stage_findings. A record carrying a timing_reference block also earns the TIMING-01 verdict: the named audio file is re-hashed, refusal codes merge into refusals, and the measured findings land in timing_findings.",
            input: read_input(
                &[("project_id", s()), ("scene_id", s())],
                &["project_id", "scene_id"],
            ),
            output: out_schema(&[
                ("scene_id", s()),
                ("valid", boolean()),
                ("refusals", arr(s())),
                ("stage_findings", arr(free_obj())),
                ("timing_findings", arr(free_obj())),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_scene_timing_get",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: false,
            profiles: &[PROFILE_SYSTEMS],
            description: "Read a scene's timing reference as a meister-timing-map/1 document, the consumption contract for the viseme bake: the audio file reference (path as authored, resolved path, SHA-256, byte count) and the marker map at exact millisecond offsets. The file's bytes are re-hashed at read: a missing file or a digest mismatch is a typed refusal, never a silent retime. The audio is hashed, never decoded or played.",
            input: read_input(
                &[("project_id", s()), ("scene_id", s())],
                &["project_id", "scene_id"],
            ),
            output: out_schema(&[
                ("scene_id", s()),
                ("format", s()),
                ("audio", free_obj()),
                ("markers", arr(free_obj())),
                ("hash_verified", boolean()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_tables_define",
            seam: false,
            group: 3,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_TABLES],
            description: "Define a typed data-table document for a project (CastleDB-shape layer, clean-room in crates/tables-core): named sheets with typed columns (id, string, int, float, bool, enum, ref-to-sheet, list) and rows, validated at define time — type violations, duplicate ids, and dangling references are refused with named codes and nothing is stored. A second define of the same tables_id is a conflict.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("tables_id", s()),
                    ("tables", free_obj()),
                ],
                &["project_id", "tables_id", "tables"],
            ),
            output: out_schema(&[
                ("tables_id", s()),
                ("sheets", integer()),
                ("rows", integer()),
                ("valid", boolean()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_tables_validate",
            seam: false,
            group: 3,
            rung: 3,
            record_carrying: false,
            profiles: &[PROFILE_TABLES],
            description: "Re-run the tables-core validator (schema, type checks, duplicate-id and dangling-reference integrity) over a stored data-table document and report the verdict with sheet and row counts. Read-only.",
            input: read_input(
                &[("project_id", s()), ("tables_id", s())],
                &["project_id", "tables_id"],
            ),
            output: out_schema(&[
                ("tables_id", s()),
                ("sheets", integer()),
                ("rows", integer()),
                ("valid", boolean()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_tables_export",
            seam: false,
            group: 3,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_TABLES],
            description: "Export a stored data-table document to the deterministic meister-tables-export/1 JSON (sheets keyed by name, rows sorted by id, keys sorted; byte-identical across runs). The export is stored as a record carrying its SHA-256 and the export document — the one canonical artefact game code consumes.",
            input: record_input(
                &[("project_id", s()), ("tables_id", s())],
                &["project_id", "tables_id"],
            ),
            output: out_schema(&[
                ("tables_id", s()),
                ("sha256", s()),
                ("sheets", integer()),
                ("rows", integer()),
                ("export", free_obj()),
            ]),
            annotations: write_ann(),
        },
        // ---- Group 4: Dialogue and narrative creation (Rung 3) ----
        ToolSpec {
            name: "meister_dialogue_author",
            seam: false,
            group: 4,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Author dialogue as structured game data: lines, speakers, choices, and conditions — never loose prose.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("dialogue_id", s()),
                    ("lines", arr(free_obj())),
                ],
                &["project_id", "dialogue_id", "lines"],
            ),
            output: out_schema(&[("dialogue_id", s()), ("line_count", integer())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_dialogue_get",
            seam: false,
            group: 4,
            rung: 3,
            record_carrying: false,
            profiles: &[PROFILE_NARRATIVE],
            description: "Read one authored dialogue record with its branching and continuity effects.",
            input: read_input(
                &[("project_id", s()), ("dialogue_id", s())],
                &["project_id", "dialogue_id"],
            ),
            output: out_schema(&[("dialogue_id", s()), ("lines", arr(free_obj()))]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_dialogue_import_ink",
            seam: false,
            group: 4,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Import one dialogue from an ink-JSON interchange document (profile meister-ink-json/1, VN-2): the named knot becomes an authored dialogue through the same validation as meister_dialogue_author. Canon lives in meister records, never in .ink.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("dialogue_id", s()),
                    ("ink", free_obj()),
                ],
                &["project_id", "dialogue_id", "ink"],
            ),
            output: out_schema(&[("dialogue_id", s()), ("line_count", integer())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_reaction_set",
            seam: false,
            group: 4,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Set a character's whole-body reaction profile for an emotion: posture, gesture, and stance — expression is never only a face.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("character_id", s()),
                    ("emotion", s()),
                    ("posture", s()),
                    ("gesture", s()),
                    ("stance", s()),
                ],
                &[
                    "project_id",
                    "character_id",
                    "emotion",
                    "posture",
                    "gesture",
                    "stance",
                ],
            ),
            output: out_schema(&[("character_id", s()), ("emotion", s()), ("status", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_persona_define",
            seam: false,
            group: 4,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Define a persona-emotion/1 spec: the closed [EMOTION:...] tag table with its hold and neutral fallback, validated and stored under its canonical SHA-256.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("persona_id", s()),
                    ("spec", free_obj()),
                ],
                &["project_id", "persona_id", "spec"],
            ),
            output: out_schema(&[
                ("persona_id", s()),
                ("sha256", s()),
                ("tags", integer()),
                ("valid", boolean()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_persona_bake",
            seam: false,
            group: 4,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Bake one authored passage against a stored persona spec: timed phoneme tokens become estate-faceparams/1 mouth frames and its emotion tags become timed expression events, frozen as a persona-bake/1 record.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("persona_id", s()),
                    ("bake_id", s()),
                    ("text", s()),
                    ("tokens", arr(free_obj())),
                ],
                &["project_id", "persona_id", "bake_id", "text", "tokens"],
            ),
            output: out_schema(&[
                ("bake_id", s()),
                ("persona_id", s()),
                ("spec_sha256", s()),
                ("frames", integer()),
                ("events", integer()),
            ]),
            annotations: write_ann(),
        },
        // ---- Group 5: Story, plot, and level making (Rung 3) ----
        ToolSpec {
            name: "meister_story_define",
            seam: false,
            group: 5,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Define a story arc record: beats, quests and objectives, character arcs, and branching endings.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("arc_id", s()),
                    ("beats", arr(free_obj())),
                ],
                &["project_id", "arc_id", "beats"],
            ),
            output: out_schema(&[("arc_id", s()), ("beat_count", integer())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_level_compose",
            seam: false,
            group: 5,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Compose a level record: layout and scene composition, triggers, schedules, progression gates, and minigame placement.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("level_id", s()),
                    ("layout", free_obj()),
                    ("triggers", arr(free_obj())),
                ],
                &["project_id", "level_id", "layout"],
            ),
            output: out_schema(&[("level_id", s()), ("status", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_playtest_generate",
            seam: false,
            group: 5,
            rung: 3,
            record_carrying: false,
            profiles: &[PROFILE_NARRATIVE],
            description: "Generate deterministic playthroughs from the authored graph: every ending reached or the gap reported, never asserted.",
            input: read_input(
                &[("project_id", s()), ("graph_ref", s())],
                &["project_id", "graph_ref"],
            ),
            output: out_schema(&[("playthroughs", integer()), ("endings_reached", integer())]),
            annotations: ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(true)
                .open_world(false),
        },
        // ---- Group 6: Content standards and accessibility (Rung 6) ----
        ToolSpec {
            name: "meister_rating_record",
            seam: false,
            group: 6,
            rung: 6,
            record_carrying: true,
            profiles: &[PROFILE_QA],
            description: "Record rating metadata for a project under one scheme (ESRB, PEGI, IARC) with its content descriptors.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("scheme", s_enum(&["esrb", "pegi", "iarc"])),
                    ("rating", s()),
                    ("descriptors", arr(s())),
                ],
                &["project_id", "scheme", "rating"],
            ),
            output: out_schema(&[("project_id", s()), ("scheme", s()), ("rating", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_accessibility_check",
            seam: false,
            group: 6,
            rung: 6,
            record_carrying: false,
            profiles: &[PROFILE_QA],
            description: "Check a project's accessibility surfaces: photosafety flash and transition-rate hard limits, colour-vision-safe palettes, subtitle and text-scaling contracts.",
            input: read_input(&[("project_id", s())], &["project_id"]),
            output: out_schema(&[
                ("project_id", s()),
                ("photosafety", s()),
                ("palette", s()),
                ("subtitles", s()),
                ("findings", arr(s())),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_content_summary",
            seam: false,
            group: 6,
            rung: 6,
            record_carrying: false,
            profiles: &[PROFILE_QA],
            description: "Read a project's plain-language summary of what the game contains, with its content tags.",
            input: read_input(&[("project_id", s())], &["project_id"]),
            output: out_schema(&[("project_id", s()), ("summary", s()), ("tags", arr(s()))]),
            annotations: read_ann(),
        },
        // ---- Group 7: Asset routing and provenance (Rung 5) ----
        ToolSpec {
            name: "meister_asset_intake",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: true,
            profiles: &[PROFILE_ASSETS],
            description: "Intake one media artifact: hash, provenance (including art-tool provenance per asset), and routing record. Specialist work stays with its owner.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("asset_id", s()),
                    (
                        "sha256",
                        json!({"type": "string", "pattern": "^[0-9a-f]{64}$"}),
                    ),
                    ("kind", s()),
                    ("provenance", free_obj()),
                    ("chain", free_obj()),
                    ("drift", free_obj()),
                ],
                &["project_id", "asset_id", "sha256", "kind", "provenance"],
            ),
            output: out_schema(&[("asset_id", s()), ("sha256", s()), ("status", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_asset_route",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: true,
            profiles: &[PROFILE_ASSETS],
            description: "Record a handoff of one asset to its owning specialist: lumen (media), eigenstyle (voice style), bloch (lessons), fathom (clean-room study). Meister re-implements nothing.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("asset_id", s()),
                    (
                        "target",
                        s_enum(&["lumen", "eigenstyle", "bloch", "fathom"]),
                    ),
                    ("purpose", s()),
                    ("mode", s_enum(&["spec", "asset"])),
                ],
                &["project_id", "asset_id", "target", "purpose"],
            ),
            output: out_schema(&[("asset_id", s()), ("target", s()), ("handoff_id", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_asset_chain_get",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Inspect one asset's keeper chain: governing reference, candidate history, gate reference. An incomplete chain is not a keeper.",
            input: read_input(
                &[("project_id", s()), ("asset_id", s())],
                &["project_id", "asset_id"],
            ),
            output: out_schema(&[
                ("asset_id", s()),
                ("chain_complete", boolean()),
                ("chain", free_obj()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_avatar_transfer",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Transfer one avatar's setup onto another: hierarchy matching, component and blendshape copy, controller adaptation. A pure document transform over the folded avatar-transfer-core; returns the transfer report, the adapted target, and the adapted asset table.",
            input: read_input(
                &[
                    ("assets", free_obj()),
                    ("source", free_obj()),
                    ("target", free_obj()),
                    ("options", free_obj()),
                ],
                &["assets", "source", "target"],
            ),
            output: out_schema(&[
                ("report", free_obj()),
                ("target", free_obj()),
                ("assets", free_obj()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_osf_decode",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Decode OpenSeeFace protocol frames (hex, 1785 bytes each) into an estate-faceparams/1 take: the 11 C4 face parameters per frame plus the raw features in aux. A pure transform over the bytes; success=0 frames hold the previous parameters.",
            input: read_input(&[("frames_hex", arr(s()))], &["frames_hex"]),
            output: out_schema(&[
                ("stream", s()),
                ("frames", integer()),
                ("face_frames", integer()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_turn_replay",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Replay one authored companion turn (hearing, thinking, speaking stages in order) through one named avatar drive backend (live2d, vrm, or sprite) over a character core in estate-faceparams/1 shape: returns the recorded typed event stream and the speaking stage's frame. A pure transform; an out-of-order turn, an unknown backend, or a failing drive is refused by name.",
            input: read_input(
                &[
                    ("backend", s()),
                    ("character", free_obj()),
                    ("events", arr(free_obj())),
                ],
                &["backend", "character", "events"],
            ),
            output: out_schema(&[
                ("backend", s()),
                ("frame", free_obj()),
                ("events", arr(free_obj())),
                ("dropped_subscribers", arr(s())),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_commentary_run",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Run one planted game-commentary session (VTuber grill item 10): opaque gameplay frames arrive at their at_ms, a planted vision commentator answers per frame id with commentary text or a named failure, and mode time advances on the given ticks; every interval the latest frame's commentary is queued at Normal in the bounded prioritised speak queue. Returns the drained utterances, the named vision-failure events, and the counts. A pure transform; a malformed document is refused by name.",
            input: read_input(
                &[
                    ("interval_ms", integer()),
                    ("queue_capacity", integer()),
                    ("frames", arr(free_obj())),
                    ("responses", free_obj()),
                    ("ticks_ms", arr(integer())),
                ],
                &["interval_ms", "frames", "responses"],
            ),
            output: out_schema(&[
                ("utterances", arr(free_obj())),
                ("described", integer()),
                ("vision_failures", integer()),
                ("queue_drops", integer()),
                ("events", arr(free_obj())),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_rig_validate",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Validate an estate-rig/1 model (object or JSON string) against the folded meister-rig validator: valid with its part and parameter counts, or the one path-qualified refusal.",
            input: read_input(
                &[("model", json!({"type": ["object", "string"]}))],
                &["model"],
            ),
            output: out_schema(&[
                ("valid", boolean()),
                ("name", s()),
                ("parts", integer()),
                ("parameters", integer()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_rig_describe",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Describe an estate-rig/1 model: parts with rest boxes and warp stops, parameters, deformers, and the expressions/motions/loops summary (the patch-writer's view).",
            input: read_input(
                &[("model", json!({"type": ["object", "string"]}))],
                &["model"],
            ),
            output: out_schema(&[("summary", free_obj())]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_rig_measure_layers",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Measure a role-named PNG layer set (layers as {role, png_hex}) without building a rig: alpha boxes and centroids, head half-width at the eye row, iris/eye fit, mouth dark-interior measures, the clamped turn fit, and cropped-edge flags.",
            input: read_input(
                &[(
                    "layers",
                    arr(obj_schema(
                        &[("role", s()), ("png_hex", s())],
                        &["role", "png_hex"],
                    )),
                )],
                &["layers"],
            ),
            output: out_schema(&[("report", free_obj())]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_rig_auto_from_layers",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Auto-rig a role-named PNG layer set into an estate-rig/1 model with the deterministic pixel-measurement rigger: the model and its byte-stable JSON, written to output_path when one is given. Refusals by name: missing required role, partial or mixed lip set, size mismatch, empty layer.",
            input: read_input(
                &[
                    (
                        "layers",
                        arr(obj_schema(
                            &[("role", s()), ("png_hex", s())],
                            &["role", "png_hex"],
                        )),
                    ),
                    ("name", s()),
                    ("output_path", s()),
                ],
                &["layers"],
            ),
            output: out_schema(&[
                ("model", free_obj()),
                ("model_json", s()),
                ("written_path", s()),
                ("parts", integer()),
                ("parameters", integer()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_rig_render_poses",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Driven-render an estate-rig/1 model at named poses (parameter sets and/or expression names) with the meister-rig CPU render: one PNG frame (base64) plus its sha256 per pose. A gate render, not the production renderer.",
            input: read_input(
                &[
                    ("model", json!({"type": ["object", "string"]})),
                    (
                        "poses",
                        arr(obj_schema(
                            &[
                                ("name", s()),
                                ("parameters", free_obj()),
                                ("expression", s()),
                            ],
                            &["name"],
                        )),
                    ),
                ],
                &["model", "poses"],
            ),
            output: out_schema(&[(
                "frames",
                arr(obj_schema(
                    &[
                        ("name", s()),
                        ("png_base64", s()),
                        ("width", integer()),
                        ("height", integer()),
                        ("sha256", s()),
                    ],
                    &["name", "png_base64", "width", "height", "sha256"],
                )),
            )]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_rig_probe",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Probe an estate-rig/1 model with the driven render: rest and per-parameter extreme poses, reporting degenerate/folded triangles (a part shut on purpose is reported, not failed) and out-of-canvas vertices per part and pose.",
            input: read_input(
                &[("model", json!({"type": ["object", "string"]}))],
                &["model"],
            ),
            output: out_schema(&[("report", free_obj())]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_sprite_register",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: true,
            profiles: &[PROFILE_ASSETS],
            description: "Register one character's sprite-motion manifest entry (DESIGN §7: rig, art, and frozen-clip hashes, content label, freeze-chain provenance) on the project spine, or a sprite-set manifest (kind sprite-set: per-action entries with candidate/accepted/retake status). SFW entries only; a changed re-registration is a conflict, never an overwrite.",
            input: record_input(
                &[("project_id", s()), ("manifest", free_obj())],
                &["project_id", "manifest"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("character_id", s()),
                ("status", s()),
                ("record_path", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_sprite_get",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Read one character's sprite-motion registration back from the spine: the manifest exactly as registered, with its record status and path.",
            input: read_input(
                &[("project_id", s()), ("character_id", s())],
                &["project_id", "character_id"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("character_id", s()),
                ("status", s()),
                ("manifest", free_obj()),
                ("record_path", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_map_register",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: true,
            profiles: &[PROFILE_ASSETS],
            description: "Register one validated map bundle (meister-map-bundle/1: tilesets, layers, props, portals, spawns, blocking gids, chunks) on the project spine. The bundle is fully validated first (structure, nav reachability, chunk stitching, parallax order, and the layout grammar when physics is declared); failures refuse with the defects named. Identical re-register is idempotent; a changed bundle is a conflict, never an overwrite.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("bundle", free_obj()),
                    ("physics", free_obj()),
                ],
                &["project_id", "bundle"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("map_id", s()),
                ("status", s()),
                ("record_path", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_map_get",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Read one registered map bundle back from the spine: the bundle exactly as registered, with its record status and path.",
            input: read_input(
                &[("project_id", s()), ("map_id", s())],
                &["project_id", "map_id"],
            ),
            output: out_schema(&[
                ("project_id", s()),
                ("map_id", s()),
                ("status", s()),
                ("bundle", free_obj()),
                ("record_path", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_map_check",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Validate one map bundle without registering it: structural verdict, BFS nav report naming unreachable or blocked portals and spawns, chunk socket-stitching verdict, parallax verdict, and (when physics is declared) the side-scroll layout verdict against the declared jump height and gap.",
            input: read_input(
                &[("bundle", free_obj()), ("physics", free_obj())],
                &["bundle"],
            ),
            output: out_schema(&[("report", free_obj())]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_map_export",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Export one valid map bundle to an interchange format (tiled TMJ, tiled-tsx, godot text resource, or ldtk JSON). The report names the classes the format does not carry (nav grid, collision, materials, lights) — nothing is silently dropped.",
            input: read_input(
                &[("bundle", free_obj()), ("format", s())],
                &["bundle", "format"],
            ),
            output: out_schema(&[("report", free_obj())]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_map_autotile",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Derive an autotile set (wang16: the 16 four-neighbour masks; blob47: the 47 canonical eight-neighbour masks) from first_gid, with the exhaustive 2x2 seam proof run over the set and its block count reported.",
            input: read_input(
                &[
                    ("kind", s()),
                    ("first_gid", json!({"type": "integer", "minimum": 1})),
                ],
                &["kind", "first_gid"],
            ),
            output: out_schema(&[("report", free_obj())]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_map_extract",
            seam: false,
            group: 7,
            rung: 5,
            record_carrying: false,
            profiles: &[PROFILE_ASSETS],
            description: "Extract game data from a caller-supplied painting (RGBA bytes as hex, width, height, grid cell): mode tiles slices the painting into a deduplicated tileset plus the tile layer referencing it; mode props returns connected occupied-cell groups as prop boxes in cell units.",
            input: read_input(
                &[
                    ("width", json!({"type": "integer", "minimum": 1})),
                    ("height", json!({"type": "integer", "minimum": 1})),
                    ("rgba_hex", s()),
                    ("cell", json!({"type": "integer", "minimum": 1})),
                    ("mode", s()),
                ],
                &["width", "height", "rgba_hex", "cell"],
            ),
            output: out_schema(&[("report", free_obj())]),
            annotations: read_ann(),
        },
        // ---- Freeze (Rung 3, FRZ-01): verdict records ----
        ToolSpec {
            name: "meister_verdict_record",
            seam: false,
            group: 8,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Record an Owner ruling on a numbered verdict pack: the subjects it pins, by record id and current hash, and the ruling. The server records rulings; it never authors them.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("pack_id", s()),
                    ("decision_ref", s()),
                    ("subjects", arr(free_obj())),
                    ("ruling", s_enum(&["adopt", "send_back", "quarantine"])),
                    ("notes", s()),
                    (
                        "screenshots",
                        arr(obj_schema(
                            &[
                                ("scene_id", s()),
                                ("camera", s()),
                                ("tick", integer()),
                                ("size", s()),
                            ],
                            &["scene_id", "camera", "tick"],
                        )),
                    ),
                ],
                &[
                    "project_id",
                    "pack_id",
                    "decision_ref",
                    "subjects",
                    "ruling",
                ],
            ),
            output: out_schema(&[("pack_id", s()), ("ruling", s()), ("subjects", integer())]),
            annotations: write_ann(),
        },
        // ---- Group 8: Playtest and QA (Rung 6) ----
        ToolSpec {
            name: "meister_playtest_define",
            seam: false,
            group: 8,
            rung: 6,
            record_carrying: true,
            profiles: &[PROFILE_QA],
            description: "Define a scripted playthrough: half validation, half adversarial, by construction (the estate test split).",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("playtest_id", s()),
                    ("script", free_obj()),
                ],
                &["project_id", "playtest_id", "script"],
            ),
            output: out_schema(&[("playtest_id", s()), ("status", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_replay_check",
            seam: false,
            group: 8,
            rung: 6,
            record_carrying: false,
            profiles: &[PROFILE_QA],
            description: "Check a deterministic replay against its recorded hash: same inputs, byte-identical run, or the divergence reported.",
            input: read_input(
                &[("project_id", s()), ("playtest_id", s())],
                &["project_id", "playtest_id"],
            ),
            output: out_schema(&[
                ("playtest_id", s()),
                ("replay_hash", s()),
                ("matches", boolean()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_defect_record",
            seam: false,
            group: 8,
            rung: 6,
            record_carrying: true,
            profiles: &[PROFILE_QA],
            description: "Record a defect tied to authored project state, so a failure names the record it belongs to.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("defect_id", s()),
                    ("summary", s()),
                    ("state_ref", s()),
                ],
                &["project_id", "defect_id", "summary", "state_ref"],
            ),
            output: out_schema(&[("defect_id", s()), ("status", s())]),
            annotations: write_ann(),
        },
        // ---- Emit (Rung 3, EMT-01) ----
        ToolSpec {
            name: "meister_emit",
            seam: false,
            group: 5,
            rung: 3,
            record_carrying: true,
            profiles: &[PROFILE_NARRATIVE],
            description: "Emit frozen records through a named emitter into an emit-root directory: generated files plus an emit manifest with one SHA-256 per file. It never touches git.",
            input: record_input(
                &[
                    ("project_id", s()),
                    ("emitter", s()),
                    ("subjects", arr(s())),
                    ("out_dir", s()),
                ],
                &["project_id", "emitter", "subjects", "out_dir"],
            ),
            output: out_schema(&[
                ("emitter", s()),
                ("file_count", integer()),
                ("out_dir", s()),
            ]),
            annotations: write_ann(),
        },
        // ---- Group 9: Build and release handoff (Rung 8) ----
        ToolSpec {
            name: "meister_channel_list",
            seam: false,
            group: 9,
            rung: 8,
            record_carrying: false,
            profiles: &[PROFILE_RELEASE],
            description: "List the SFW channel-target registry: platforms, content-policy notes, automation class, and handoff executor per channel. Capability, not intent.",
            input: read_input(&[], &[]),
            output: out_schema(&[("channels", arr(free_obj())), ("count", integer())]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_release_prepare",
            seam: false,
            group: 9,
            rung: 8,
            record_carrying: true,
            profiles: &[PROFILE_RELEASE],
            description: "Prepare a channel handoff for a project and hand it to slipway or the channel executor. Meister never forks slipway's publish gates.",
            input: record_input(
                &[("project_id", s()), ("channel", s())],
                &["project_id", "channel"],
            ),
            output: out_schema(&[("project_id", s()), ("channel", s()), ("handoff", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_preflight_run",
            seam: false,
            group: 9,
            rung: 8,
            record_carrying: false,
            profiles: &[PROFILE_RELEASE],
            description: "Run a publish preflight for one channel: refuses the handoff when the channel's auth is missing or unverified.",
            input: read_input(
                &[("project_id", s()), ("channel", s())],
                &["project_id", "channel"],
            ),
            output: out_schema(&[("channel", s()), ("auth_status", s()), ("verdict", s())]),
            annotations: read_open_ann(),
        },
        // ---- Group 10: Channel credentials and sessions (Rung 8) ----
        ToolSpec {
            name: "meister_account_register",
            seam: false,
            group: 10,
            rung: 8,
            record_carrying: true,
            profiles: &[PROFILE_RELEASE],
            description: "Register a channel account by credential REFERENCE: channel, account identity, credential kind, and where the value lives (a pass path or Secure Vault entry). Values are never accepted, stored, or returned.",
            input: record_input(
                &[
                    ("channel", s()),
                    ("account_id", s()),
                    ("credential_kind", s()),
                    ("value_location", s()),
                ],
                &["channel", "account_id", "credential_kind", "value_location"],
            ),
            output: out_schema(&[("channel", s()), ("account_id", s()), ("status", s())]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_account_inspect",
            seam: false,
            group: 10,
            rung: 8,
            record_carrying: false,
            profiles: &[PROFILE_RELEASE],
            description: "Inspect a channel account record: scopes, expiry, and last-verified time. References and status only, never values.",
            input: read_input(
                &[("channel", s()), ("account_id", s())],
                &["channel", "account_id"],
            ),
            output: out_schema(&[
                ("channel", s()),
                ("account_id", s()),
                ("scopes", arr(s())),
                ("expiry", s()),
                ("last_verified", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_account_verify",
            seam: false,
            group: 10,
            rung: 8,
            record_carrying: false,
            profiles: &[PROFILE_RELEASE],
            description: "Run the channel's verification probe for one account, where the channel supports one; channels with no API get honest login-reference records instead.",
            input: read_input(
                &[("channel", s()), ("account_id", s())],
                &["channel", "account_id"],
            ),
            output: out_schema(&[
                ("channel", s()),
                ("verified", boolean()),
                ("checked_at", s()),
            ]),
            annotations: read_open_ann(),
        },
        // ---- Group 11: UI reference corpus ----
        // Born real in the uiref counterpart landing (2026-12-31):
        // rung 0, live at birth. The corpus module is src/uiref.rs;
        // the seed and taxonomy are the crate-root uiref.json and
        // uiref-taxonomy.json.
        ToolSpec {
            name: "meister_uiref_list_types",
            seam: false,
            group: 11,
            rung: 0,
            record_carrying: false,
            profiles: &[PROFILE_UIREF],
            description: "The UI reference taxonomy: screen-type categories and types, the closed facet lists, and the live corpus counts.",
            input: read_input(&[], &[]),
            output: out_schema(&[
                ("format", s()),
                ("categories", arr(free_obj())),
                ("facets", free_obj()),
                ("counts", free_obj()),
                ("licence", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_uiref_search_sets",
            seam: false,
            group: 11,
            rung: 0,
            record_carrying: false,
            profiles: &[PROFILE_UIREF],
            description: "Search UI reference sets by folded free text plus facet filters (style, genre, platform, view, stack class, has_video). Unrecognised facet values are excluded and reported, with a suggestion where a close match exists.",
            input: read_input(
                &[
                    ("query", s()),
                    ("style", s()),
                    ("genre", s()),
                    ("platform", s()),
                    ("view", s()),
                    ("stack_class", s()),
                    ("has_video", boolean()),
                    ("limit", integer()),
                    ("offset", integer()),
                ],
                &[],
            ),
            output: out_schema(&[
                ("total_sets", integer()),
                ("limit", integer()),
                ("offset", integer()),
                ("results", arr(free_obj())),
                ("not_understood", arr(s())),
                ("did_you_mean", free_obj()),
                ("licence", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_uiref_search_screens",
            seam: false,
            group: 11,
            rung: 0,
            record_carrying: false,
            profiles: &[PROFILE_UIREF],
            description: "Search UI reference screens by folded free text plus filters (type list, category, style, genre). Unrecognised values are excluded and reported, with a suggestion where a close match exists.",
            input: read_input(
                &[
                    ("query", s()),
                    ("type", arr(s())),
                    ("category", s()),
                    ("style", s()),
                    ("genre", s()),
                    ("limit", integer()),
                    ("offset", integer()),
                ],
                &[],
            ),
            output: out_schema(&[
                ("total_screens", integer()),
                ("limit", integer()),
                ("offset", integer()),
                ("results", arr(free_obj())),
                ("not_understood", arr(s())),
                ("did_you_mean", free_obj()),
                ("licence", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_uiref_get_set",
            seam: false,
            group: 11,
            rung: 0,
            record_carrying: false,
            profiles: &[PROFILE_UIREF],
            description: "One UI reference set in full: facets, look, every screen with its derived media addresses and provenance stamp, and the clip record where the set carries one.",
            input: read_input(&[("set", s())], &["set"]),
            output: out_schema(&[
                ("slug", s()),
                ("title", s()),
                ("project", s()),
                ("style", s()),
                ("genres", arr(s())),
                ("platforms", arr(s())),
                ("stack_class", s()),
                ("view", s()),
                ("look", s()),
                ("avg_colour", s()),
                ("screen_count", integer()),
                ("has_video", boolean()),
                ("media", free_obj()),
                ("screens", arr(free_obj())),
                ("clip", free_obj()),
                ("licence", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_uiref_get_screen",
            seam: false,
            group: 11,
            rung: 0,
            record_carrying: false,
            profiles: &[PROFILE_UIREF],
            description: "One UI reference screen: its type and derived category, label, derived media addresses, and provenance stamp.",
            input: read_input(&[("set", s()), ("screen", s())], &["set", "screen"]),
            output: out_schema(&[
                ("set", s()),
                ("slug", s()),
                ("type", s()),
                ("category", s()),
                ("label", s()),
                ("media", free_obj()),
                ("media_present", boolean()),
                ("generated_with", free_obj()),
                ("licence", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_uiref_enrol_set",
            seam: false,
            group: 11,
            rung: 0,
            record_carrying: true,
            profiles: &[PROFILE_UIREF],
            description: "Enrol one UI reference set (record-carrying: the lane envelope is required). The set is validated whole before anything is written; a refusal names the fault and leaves the corpus byte-identical.",
            input: record_input(&[("set", free_obj())], &["set"]),
            output: out_schema(&[
                ("slug", s()),
                ("screens", integer()),
                ("status", s()),
                ("licence", s()),
            ]),
            annotations: write_ann(),
        },
        // ---- Character production: coordination graph and fitting review ----
        ToolSpec {
            name: "meister_production_create",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Open a character production: id, title and character name. Four specialist branches (head, body, hair, garments), all NotStarted, no writer, fit NotRun.",
            input: record_input(
                &[("production_id", s()), ("title", s()), ("character", s())],
                &["production_id", "title", "character"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("title", s()),
                ("character", s()),
                ("branches", arr(s())),
                ("status", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_production_branch_submit",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Submit one branch (head, body, hair or garments; any other branch is refused by name) for approval, with its artefact_ref and the matched comparison_ref attached as evidence. Submitting claims the single writer slot: a submission from another branch while one is under review is refused by name (single_writer).",
            input: record_input(
                &[
                    ("production_id", s()),
                    ("branch", s()),
                    ("artefact_ref", s()),
                    ("comparison_ref", s()),
                    ("note", s()),
                ],
                &["production_id", "branch", "artefact_ref", "comparison_ref"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("branch", s()),
                ("state", s()),
                ("writer", s()),
                ("status", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_production_review",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Decide one Submitted branch (Approve or Reject) — the only route to a branch Approved, and only with the submission's matched comparison evidence attached. Either decision releases the writer slot; a Reject returns the branch to NotStarted. When all four branches are Approved the production is Approved.",
            input: record_input(
                &[
                    ("production_id", s()),
                    ("branch", s()),
                    ("decision", s_enum(&["Approve", "Reject"])),
                ],
                &["production_id", "branch", "decision"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("branch", s()),
                ("decision", s()),
                ("approved_branches", integer()),
                ("status", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_production_resume",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Return the saved character production record exactly as it stands on disk — branches, writer, comparisons and fit rounds — so a saved run resumes from its recorded state. Stores nothing.",
            input: record_input(&[("production_id", s())], &["production_id"]),
            output: out_schema(&[
                ("production_id", s()),
                ("title", s()),
                ("character", s()),
                ("status", s()),
                ("fit_status", s()),
            ]),
            annotations: read_ann(),
        },
        ToolSpec {
            name: "meister_production_compare",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Record one paired-view comparison for a branch: fit_preview_ref against review_sheet_ref, a result (Pass, Fail or NotRun), an optional weakest_crop flag naming the weakest crop, and held_out marking a view the fitting work was not tuned against.",
            input: record_input(
                &[
                    ("production_id", s()),
                    ("branch", s()),
                    ("fit_preview_ref", s()),
                    ("review_sheet_ref", s()),
                    ("result", s_enum(&["Pass", "Fail", "NotRun"])),
                    ("held_out", boolean()),
                    ("weakest_crop", s()),
                ],
                &[
                    "production_id",
                    "branch",
                    "fit_preview_ref",
                    "review_sheet_ref",
                    "result",
                ],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("branch", s()),
                ("result", s()),
                ("weakest_flagged", boolean()),
                ("comparison_count", integer()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_production_fit_review",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Record one fit review round: the 6-item checklist (each Pass, Fail or NotRun) and the evidence_ref. The fit is Approved only when rounds >= 3, the latest checklist is all Pass, no recorded comparison is Fail or NotRun, every branch carries a comparison, and a held-out view has passed; the answer names every blocking item.",
            input: record_input(
                &[
                    ("production_id", s()),
                    ("checklist", arr(s_enum(&["Pass", "Fail", "NotRun"]))),
                    ("evidence_ref", s()),
                ],
                &["production_id", "checklist", "evidence_ref"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("round", integer()),
                ("approved", boolean()),
                ("fit_status", s()),
                ("blocking", arr(s())),
            ]),
            annotations: write_ann(),
        },
        // ---- Shot planning: the anime production workflow spine ----
        // Production workflow adapted from anime-studio by seeconever (MIT).
        ToolSpec {
            name: "meister_shotplan_create",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Open a shotplan production: id, title, fps (default 24) and identity blocks (exactly 6 lines and exactly 5 hex palette colours each; malformed blocks are refused by name). Nine steps, all NotStarted.",
            input: record_input(
                &[
                    ("production_id", s()),
                    ("title", s()),
                    ("fps", integer()),
                    ("identity", arr(free_obj())),
                ],
                &["production_id", "title", "identity"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("title", s()),
                ("fps", integer()),
                ("status", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_shotplan_shots_set",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Set the step-3 shot table. Route must be LayeredCode, SpecTimeline or Stage3D (any other route is refused by name, NoRouteForShot); per shot, hold spans must be contiguous from frame 0 and sum exactly to round(seconds * fps), refused with the arithmetic shown.",
            input: record_input(
                &[("production_id", s()), ("shots", arr(free_obj()))],
                &["production_id", "shots"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("shot_count", integer()),
                ("total_frames", integer()),
                ("status", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_shotplan_step_advance",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Advance one production step to Approved, in order (skipping is refused). Gate steps 3, 4 and 5 require an artefact_ref and a gate_note and record a GateRecord. Step 9 (edit) is refused here: approving it is meister_shotplan_review's act only.",
            input: record_input(
                &[
                    ("production_id", s()),
                    ("step", integer()),
                    ("artefact_ref", s()),
                    ("gate_note", s()),
                ],
                &["production_id", "step"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("step", integer()),
                ("state", s()),
                ("status", s()),
            ]),
            annotations: write_ann(),
        },
        ToolSpec {
            name: "meister_shotplan_review",
            seam: false,
            group: 3,
            rung: 2,
            record_carrying: true,
            profiles: &[PROFILE_SYSTEMS],
            description: "Record one review round: the 13-item checklist (each Pass, Fail or NotRun), the weakest list (at most 3) and the evidence strip reference. The production is Approved only when rounds >= 3 and the latest round has zero Fail and zero NotRun; refusals name the blocking items.",
            input: record_input(
                &[
                    ("production_id", s()),
                    ("checklist", arr(s_enum(&["Pass", "Fail", "NotRun"]))),
                    ("weakest", arr(s())),
                    ("evidence_strip_ref", s()),
                ],
                &["production_id", "checklist", "evidence_strip_ref"],
            ),
            output: out_schema(&[
                ("production_id", s()),
                ("round", integer()),
                ("approved", boolean()),
                ("status", s()),
                ("blocking", arr(s())),
            ]),
            annotations: write_ann(),
        },
        // ---- Cross-cutting: the lane gate, live at Rung 0 ----
        ToolSpec {
            name: "meister_lane_check",
            seam: false,
            group: 0,
            rung: 0,
            record_carrying: false,
            profiles: &[PROFILE_CORE],
            description: "Run the lane gate over a candidate record envelope and return its verdict (allow, or refuse with the typed lane code). Stores nothing; this is the Rung 0 gate, demonstrable.",
            input: read_input(
                &[
                    ("record_id", s()),
                    ("origin_lane", s()),
                    ("content_label", s()),
                    ("evidence", s()),
                ],
                &["origin_lane", "content_label", "evidence"],
            ),
            output: out_schema(&[
                ("verdict", s_enum(&["allow", "refuse"])),
                (
                    "refusal_code",
                    json!({"type": ["string", "null"], "enum": ["lane_mismatch", "lane_unclassified", null]}),
                ),
                ("reason", s()),
            ]),
            annotations: read_ann(),
        },
    ]
}

/// The tool definitions served under `profile`, built from the
/// catalog, in catalog order.
pub fn tool_definitions(profile: &Profile) -> Vec<Tool> {
    specs()
        .into_iter()
        .filter(|spec| profile.serves(spec))
        .map(|spec| {
            let Value::Object(input_map) = spec.input else {
                unreachable!("catalog input schemas are objects");
            };
            let Value::Object(output_map) = spec.output else {
                unreachable!("catalog output schemas are objects");
            };
            let mut tool = Tool::new(spec.name, spec.description, input_map)
                .with_annotations(spec.annotations);
            tool.output_schema = Some(Arc::new(output_map));
            let mut meta = Map::new();
            if spec.seam {
                // The honesty marker: a seam announces itself in
                // its served definition, before any call.
                meta.insert("seam".to_string(), json!(true));
                meta.insert("rung".to_string(), json!(spec.rung));
            }
            if spec.name == crate::app::BACKING_TOOL {
                // The MCP Apps link (SEP-1865): the board's primary
                // backing tool names its ui:// resource on its
                // definition, where hosts read it from tools/list.
                let ui_meta = crate::app::tool_ui_meta();
                meta.insert("ui".to_string(), ui_meta.0["ui"].clone());
            }
            if !meta.is_empty() {
                tool = tool.with_meta(MetaObject(meta));
            }
            tool
        })
        .collect()
}

/// Look up one catalog entry by wire name.
pub fn spec_named(name: &str) -> Option<ToolSpec> {
    specs().into_iter().find(|spec| spec.name == name)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn catalog_is_complete_and_bounded() {
        let all = specs();
        assert_eq!(all.len(), 74);
        // Every group 1..=10 carries at least two tools.
        for group in 1..=11u8 {
            let count = all.iter().filter(|s| s.group == group).count();
            assert!(count >= 2, "group {group} has {count} tools");
        }
        // Names are unique and prefixed.
        let mut names: Vec<&str> = all.iter().map(|s| s.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 74);
        assert!(names.iter().all(|n| n.starts_with("meister_")));
    }

    /// The honesty contract: the seam set is exactly the set of
    /// tools whose handlers are not built yet. When a tool becomes
    /// real its name leaves this list in the same change that
    /// clears its marker; a name here without `seam: true` (or a
    /// marker without a name here) fails this test. The twelve
    /// Rung 6/8 seams (Groups 6, 8, 9, 10) became real on
    /// 2026-12-01 (dual-usability census M1); the set is empty
    /// and this test now guards that no tool regresses to a seam
    /// without the regression being a deliberate, listed act.
    #[test]
    fn seam_marker_names_exactly_the_unbuilt_tools() {
        const EXPECTED_SEAMS: &[&str] = &[];
        let marked: Vec<&str> = specs()
            .into_iter()
            .filter(|s| s.seam)
            .map(|s| s.name)
            .collect();
        assert_eq!(marked.len(), EXPECTED_SEAMS.len(), "seam set: {marked:?}");
        for name in EXPECTED_SEAMS {
            assert!(marked.contains(name), "{name} lost its seam marker");
        }
    }

    /// The served definitions carry the marker: a client reading
    /// `tools/list` can tell a seam from a real tool without
    /// calling either.
    #[test]
    fn served_definitions_carry_the_seam_marker() {
        let full = profile_named(PROFILE_FULL).expect("the full profile");
        let defs = tool_definitions(full);
        assert_eq!(defs.len(), 74);
        for def in &defs {
            let spec = spec_named(&def.name).expect("a catalog spec");
            match (&def.meta, spec.seam) {
                (Some(meta), true) => {
                    assert_eq!(meta.0["seam"], json!(true), "{}", def.name);
                    assert_eq!(meta.0["rung"], json!(spec.rung), "{}", def.name);
                }
                // The one non-seam _meta a definition may carry:
                // the MCP Apps link on the board's backing tool.
                (Some(meta), false) if def.name == crate::app::BACKING_TOOL => {
                    assert_eq!(
                        meta.0["ui"]["resourceUri"],
                        json!(crate::app::BOARD_URI),
                        "{}",
                        def.name
                    );
                    assert!(meta.0.get("seam").is_none(), "{}", def.name);
                }
                (None, false) => {}
                (meta, seam) => panic!(
                    "{}: marker presence {meta:?} disagrees with seam flag {seam}",
                    def.name
                ),
            }
        }
    }

    #[test]
    fn every_schema_is_an_object_with_properties() {
        for spec in specs() {
            for schema in [&spec.input, &spec.output] {
                assert_eq!(schema["type"], "object", "{} schema", spec.name);
                assert!(
                    schema.get("properties").is_some_and(Value::is_object),
                    "{} schema lacks explicit properties",
                    spec.name
                );
            }
        }
    }

    #[test]
    fn record_carrying_tools_require_the_envelope() {
        for spec in specs() {
            if spec.record_carrying {
                let required = spec.input["required"].as_array().expect("required list");
                assert!(
                    required.iter().any(|r| r == "envelope"),
                    "{} is record-carrying but does not require envelope",
                    spec.name
                );
            }
        }
    }

    // ---------- profiles (EFLO-02): validation ----------

    /// The served set a profile DECLARES, resolved from `PROFILES`
    /// alone (never from the tools' own `profiles`), so it is an
    /// independent oracle for the double entry.
    fn declared_set(name: &str) -> BTreeSet<&'static str> {
        let own = |base: &str| -> BTreeSet<&'static str> {
            base_tools(PROFILES, base)
                .expect("a declared base profile")
                .iter()
                .copied()
                .collect()
        };
        let profile = PROFILES
            .iter()
            .find(|p| p.name == name)
            .expect("a declared profile");
        let mut set = own(PROFILE_CORE);
        match profile.kind {
            ProfileKind::Base { .. } => set.extend(own(name)),
            ProfileKind::Bundle { members } => {
                for member in members {
                    set.extend(own(member));
                }
            }
            ProfileKind::Full => set.extend(specs().iter().map(|s| s.name)),
        }
        set
    }

    fn catalog_tags() -> Vec<(&'static str, &'static [&'static str])> {
        specs().iter().map(|s| (s.name, s.profiles)).collect()
    }

    #[test]
    fn declared_profiles_pass_the_catalog_check() {
        assert_eq!(check_declared_profiles(), Ok(()));
        let names: Vec<&str> = PROFILES.iter().map(|p| p.name).collect();
        assert_eq!(
            names,
            [
                "core",
                "canon",
                "systems",
                "tables",
                "narrative",
                "assets",
                "qa",
                "release",
                "niflheim-floor",
                "full"
            ]
        );
    }

    #[test]
    fn every_tool_is_in_core_or_a_non_full_profile() {
        let non_full: Vec<&str> = PROFILES
            .iter()
            .filter(|p| !matches!(p.kind, ProfileKind::Full))
            .map(|p| p.name)
            .collect();
        for spec in specs() {
            assert!(
                non_full.iter().any(|p| declared_set(p).contains(spec.name)),
                "{} is served by no non-full profile",
                spec.name
            );
        }
    }

    #[test]
    fn full_equals_the_catalog_and_bundles_are_unions() {
        let catalog: BTreeSet<&str> = specs().iter().map(|s| s.name).collect();
        assert_eq!(declared_set(PROFILE_FULL), catalog);
        let mut union = declared_set(PROFILE_CORE);
        union.extend(declared_set(PROFILE_SYSTEMS));
        union.extend(declared_set(PROFILE_NARRATIVE));
        assert_eq!(declared_set(PROFILE_NIFLHEIM_FLOOR), union);
        // Every bundle is a union of declared base profiles.
        for profile in PROFILES {
            if let ProfileKind::Bundle { members } = profile.kind {
                for member in members {
                    assert!(base_tools(PROFILES, member).is_some(), "{member}");
                }
            }
        }
    }

    #[test]
    fn profile_membership_is_the_plan_of_record() {
        // Served-set sizes: core, then core + the profile's own.
        let sizes: Vec<(&str, usize)> = PROFILES
            .iter()
            .map(|p| (p.name, declared_set(p.name).len()))
            .collect();
        assert_eq!(
            sizes,
            [
                ("core", 4),
                ("canon", 7),
                ("systems", 19),
                ("tables", 7),
                ("narrative", 14),
                ("assets", 25),
                ("qa", 10),
                ("release", 10),
                ("niflheim-floor", 29),
                ("full", 68)
            ]
        );
        // Core is four tools, all read-only.
        let core = declared_set(PROFILE_CORE);
        for spec in specs() {
            if core.contains(spec.name) {
                assert_eq!(spec.annotations.read_only_hint, Some(true), "{}", spec.name);
                assert!(!spec.record_carrying, "{}", spec.name);
            }
        }
        // Group placement: 3 → systems, 4–5 → narrative (except
        // level_compose → systems, and the tables tools → tables,
        // split out of systems by the 2026-12-06 ruling), 7 →
        // assets, 6 and 8 → qa, 9–10 → release.
        for spec in specs() {
            let expected: &[&str] = match (spec.group, spec.name) {
                (_, "meister_tables_define")
                | (_, "meister_tables_validate")
                | (_, "meister_tables_export") => &[PROFILE_TABLES],
                (_, "meister_level_compose") | (3, _) => &[PROFILE_SYSTEMS],
                // The Rung 3 freeze and emit tools join the
                // narrative profile (its declaration says so),
                // whatever their groups.
                (_, "meister_verdict_record") => &[PROFILE_NARRATIVE],
                (4 | 5, _) => &[PROFILE_NARRATIVE],
                (7, _) => &[PROFILE_ASSETS],
                (6 | 8, _) => &[PROFILE_QA],
                (9 | 10, _) => &[PROFILE_RELEASE],
                _ => continue,
            };
            assert_eq!(spec.profiles, expected, "{}", spec.name);
        }
    }

    // ---------- profile selection (EFLO-03): validation ----------

    #[test]
    fn each_profile_serves_exactly_its_declared_set() {
        // The serving path reads the tools' own `profiles`; the
        // oracle reads `PROFILES`. They must agree for every profile.
        for profile in PROFILES {
            let served: BTreeSet<&str> = specs()
                .iter()
                .filter(|spec| profile.serves(spec))
                .map(|spec| spec.name)
                .collect();
            assert_eq!(served, declared_set(profile.name), "{}", profile.name);
            let listed: BTreeSet<String> = tool_definitions(profile)
                .iter()
                .map(|tool| tool.name.to_string())
                .collect();
            let declared: BTreeSet<String> = declared_set(profile.name)
                .iter()
                .map(|name| (*name).to_string())
                .collect();
            assert_eq!(listed, declared, "{}", profile.name);
        }
    }

    #[test]
    fn selection_defaults_to_core_and_takes_every_declared_name() {
        assert_eq!(select_profile(None).unwrap().name, "core");
        for profile in PROFILES {
            let raw = std::ffi::OsString::from(profile.name);
            assert_eq!(select_profile(Some(&raw)).unwrap().name, profile.name);
        }
    }

    #[test]
    fn carrying_profiles_name_where_a_tool_lives() {
        let carriers = |name: &str| carrying_profiles(&spec_named(name).unwrap());
        assert_eq!(
            carriers("meister_scene_define"),
            ["systems", "niflheim-floor"]
        );
        assert_eq!(carriers("meister_tables_define"), ["tables"]);
        assert_eq!(carriers("meister_cast_lock"), ["canon"]);
        assert_eq!(carriers("meister_account_verify"), ["release"]);
        // A core tool lives in every launchable profile.
        assert_eq!(carriers("meister_lane_check").len(), PROFILES.len() - 1);
    }

    // ---------- profiles (EFLO-02): adversarial ----------

    mod adversarial {
        use super::*;

        #[test]
        fn a_tool_with_no_profile_fails() {
            let mut tools = catalog_tags();
            tools.push(("meister_orphan", &[]));
            assert_eq!(
                check_profiles(&tools, PROFILES),
                Err(ProfileError::ToolWithoutProfile("meister_orphan".into()))
            );
        }

        #[test]
        fn a_profile_naming_an_unknown_tool_fails() {
            // The Rung 3 tools the plan places in `narrative` do not
            // exist yet: declaring one early is exactly this failure.
            let profiles = [
                Profile {
                    name: PROFILE_CORE,
                    kind: ProfileKind::Base {
                        tools: &["meister_lane_check"],
                    },
                },
                Profile {
                    name: PROFILE_NARRATIVE,
                    kind: ProfileKind::Base {
                        tools: &["meister_emit"],
                    },
                },
                Profile {
                    name: PROFILE_FULL,
                    kind: ProfileKind::Full,
                },
            ];
            let tools: [(&str, &[&str]); 1] = [("meister_lane_check", &[PROFILE_CORE])];
            assert_eq!(
                check_profiles(&tools, &profiles),
                Err(ProfileError::UnknownTool {
                    profile: "narrative".into(),
                    tool: "meister_emit".into()
                })
            );
        }

        #[test]
        fn a_bundle_containing_release_fails() {
            let profiles = [
                Profile {
                    name: PROFILE_CORE,
                    kind: ProfileKind::Base {
                        tools: &["meister_lane_check"],
                    },
                },
                Profile {
                    name: PROFILE_RELEASE,
                    kind: ProfileKind::Base {
                        tools: &["meister_channel_list"],
                    },
                },
                Profile {
                    name: "ship-it",
                    kind: ProfileKind::Bundle {
                        members: &[PROFILE_CORE, PROFILE_RELEASE],
                    },
                },
                Profile {
                    name: PROFILE_FULL,
                    kind: ProfileKind::Full,
                },
            ];
            let tools: [(&str, &[&str]); 2] = [
                ("meister_lane_check", &[PROFILE_CORE]),
                ("meister_channel_list", &[PROFILE_RELEASE]),
            ];
            assert_eq!(
                check_profiles(&tools, &profiles),
                Err(ProfileError::BundleCarriesRelease("ship-it".into()))
            );
        }

        #[test]
        fn a_tool_whose_profiles_disagree_with_the_declaration_fails() {
            // Tagged into a profile that does not name it.
            let mut tools = catalog_tags();
            let index = tools
                .iter()
                .position(|(name, _)| *name == "meister_cast_add")
                .unwrap();
            tools[index].1 = &[PROFILE_QA];
            assert_eq!(
                check_profiles(&tools, PROFILES),
                Err(ProfileError::MembershipMismatch {
                    tool: "meister_cast_add".into()
                })
            );
            // Tagged into a profile nobody declared, a bundle, or full.
            for bad in ["nope", PROFILE_NIFLHEIM_FLOOR, PROFILE_FULL] {
                let tags = [bad];
                let mut tools: Vec<(&str, &[&str])> = catalog_tags();
                tools[index].1 = &tags;
                assert_eq!(
                    check_profiles(&tools, PROFILES),
                    Err(ProfileError::UnknownProfile {
                        tool: "meister_cast_add".into(),
                        profile: bad.into()
                    })
                );
            }
        }

        #[test]
        fn selection_refuses_anything_but_an_exact_declared_name() {
            for bad in [
                "",
                "nope",
                "Core",
                "CORE",
                " core",
                "core ",
                "core,canon",
                "core\n",
            ] {
                let raw = std::ffi::OsString::from(bad);
                assert_eq!(
                    select_profile(Some(&raw)).map(|p| p.name),
                    Err(bad.to_string()),
                    "{bad:?} must not select a profile"
                );
            }
        }

        #[cfg(unix)]
        #[test]
        fn selection_refuses_a_non_utf8_value() {
            use std::os::unix::ffi::OsStrExt;
            let raw = std::ffi::OsStr::from_bytes(b"core\xff");
            assert!(select_profile(Some(raw)).is_err());
        }

        #[test]
        fn no_launchable_profile_but_release_carries_a_release_tool() {
            for spec in specs() {
                if spec.group == 9 || spec.group == 10 {
                    assert_eq!(carrying_profiles(&spec), ["release"], "{}", spec.name);
                }
            }
        }

        #[test]
        fn malformed_declarations_fail() {
            let tools: [(&str, &[&str]); 1] = [("meister_lane_check", &[PROFILE_CORE])];
            let core = || Profile {
                name: PROFILE_CORE,
                kind: ProfileKind::Base {
                    tools: &["meister_lane_check"],
                },
            };
            let full = || Profile {
                name: PROFILE_FULL,
                kind: ProfileKind::Full,
            };
            assert_eq!(
                check_profiles(&tools, &[full()]),
                Err(ProfileError::MissingProfile(PROFILE_CORE))
            );
            assert_eq!(
                check_profiles(&tools, &[core()]),
                Err(ProfileError::MissingProfile(PROFILE_FULL))
            );
            assert_eq!(
                check_profiles(&tools, &[core(), core(), full()]),
                Err(ProfileError::DuplicateProfile("core".into()))
            );
            // A bundle of a bundle, or of an undeclared profile.
            let nested = Profile {
                name: "nested",
                kind: ProfileKind::Bundle {
                    members: &[PROFILE_FULL],
                },
            };
            assert_eq!(
                check_profiles(&tools, &[core(), nested, full()]),
                Err(ProfileError::BundleMemberNotBase {
                    bundle: "nested".into(),
                    member: "full".into()
                })
            );
        }
    }
}
