//! The `Store` method block: project and record operations. (Split from `store.rs`, 2026-12-25.)

use super::census::{
    Census, SYSTEM_KINDS, scene_graph_shape, scene_refusals, validate_system_spec,
};
use super::descent::{validate_chamber_scenes, validate_descent_layout, validate_level_narrative};
use super::emit::{
    ASSET_KINDS, CHAIN_FIELDS, EMITTERS, GENESIS_KEYS, WEB_VN_PRESENTER, chain_field_present,
    chain_has_custody_node, content_module, dialogue_nodes, genesis_block, lvn_escape_string,
    lvn_literal, param_inject_profile, record_hash, render_lvn_line, render_renpy_line,
    rpy_escape_string, rpy_ident, rpy_literal, story_nodes,
};
use super::files::{read_json_file, write_json_atomic};
use super::identity::{validate_identity, validate_lock};
use super::qa::validate_screenshots;
use super::stage::{stage_shape, stage_verdict};
use super::support::{
    ENGINES, GENRE_PACKS, arg_id, canon_facts, canonical_json, is_hex64, lock_body, lock_store,
    map_body, req_text, secondary_packs, slugify, sprite_body, valid_id,
};
use super::timing::{
    MAX_TIMING_AUDIO_BYTES, MAX_TIMING_MARKERS, MAX_TIMING_OFFSET_MS, TIMING_MARKER_KINDS,
    TimingVerdict, timing_reference_shape,
};
use super::validate::{validate_dialogue_lines, validate_story_beats, validate_unlock};
use super::*;

impl Store {
    /// A store at an explicit root (tests, gate drivers).
    pub fn new(root: PathBuf) -> Self {
        Store {
            root,
            emit_root: None,
            lock_wait: LOCK_WAIT,
        }
    }

    /// A store with an emit root (tests, gate drivers).
    pub fn with_emit_root(mut self, emit_root: PathBuf) -> Self {
        self.emit_root = Some(emit_root);
        self
    }

    /// Run one mutation. The plan — every validation for the call,
    /// read-only — runs twice: once before the lock, so a refused
    /// call returns having touched nothing, not even the lock
    /// file; and once under the lock, so the write commits against
    /// the state it was validated on. Only then is anything
    /// written.
    pub(crate) fn mutate(&self, plan: impl Fn() -> StoreResult<Planned>) -> StoreResult<Value> {
        plan()?;
        let _guard = lock_store(&self.root, self.lock_wait)?;
        let planned = plan()?;
        if let Some((file, record)) = &planned.write {
            write_json_atomic(file, record)?;
        }
        Ok(planned.body)
    }

    /// The serving store: root from the environment contract in
    /// the module docs, with the XDG config file (see
    /// `crate::config_file`) as the layer below the environment.
    pub fn from_env() -> Self {
        let store = Self::from_env_root();
        if let Ok(emit_root) = std::env::var(ENV_EMIT_ROOT)
            && !emit_root.trim().is_empty()
        {
            return store.with_emit_root(PathBuf::from(emit_root));
        }
        if let Some(emit_root) = crate::config_file::global().emit_root.clone() {
            return store.with_emit_root(emit_root);
        }
        store
    }

    pub(super) fn from_env_root() -> Self {
        if let Ok(root) = std::env::var(ENV_ROOT)
            && !root.trim().is_empty()
        {
            return Store::new(PathBuf::from(root));
        }
        if let Some(root) = crate::config_file::global().projects_root.clone() {
            return Store::new(root);
        }
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return Store::new(PathBuf::from(xdg).join("meister").join("projects"));
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Store::new(
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("meister")
                    .join("projects"),
            );
        }
        Store::new(PathBuf::from("meister-projects"))
    }

    pub(super) fn project_dir(&self, project_id: &str) -> PathBuf {
        self.root.join(project_id)
    }

    /// The store root: sibling record families (see
    /// `shotplan`) live under it beside the project dirs.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn project_file(&self, project_id: &str) -> PathBuf {
        self.project_dir(project_id).join("project.json")
    }

    pub(super) fn scene_file(&self, project_id: &str, scene_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("scenes")
            .join(format!("{scene_id}.json"))
    }

    pub(super) fn level_file(&self, project_id: &str, level_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("levels")
            .join(format!("{level_id}.json"))
    }

    pub(super) fn tables_file(&self, project_id: &str, tables_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("tables")
            .join(format!("{tables_id}.json"))
    }

    pub(super) fn tables_export_file(&self, project_id: &str, tables_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("tables")
            .join(format!("{tables_id}.export.json"))
    }

    pub(super) fn narrative_file(&self, project_id: &str, name: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("narrative")
            .join(format!("{name}.json"))
    }

    pub(super) fn system_file(&self, project_id: &str, system_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("systems")
            .join(format!("{system_id}.json"))
    }

    pub(super) fn cast_file(&self, project_id: &str, character_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("cast")
            .join(format!("{character_id}.json"))
    }

    // ---------------------------------------------------------------
    // Group 1 — project scaffolding
    // ---------------------------------------------------------------

    /// `meister_project_create`: scaffold a project record set.
    /// Validates everything before writing anything; a duplicate
    /// project id is a conflict, never an overwrite.
    pub fn create_project(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_create_project(args))
    }

    pub(super) fn plan_create_project(&self, args: &Value) -> StoreResult<Planned> {
        let name = req_text(args, "name", MAX_NAME_CHARS)?;
        let engine = req_text(args, "engine", MAX_TEXT_CHARS)?;
        if !ENGINES.contains(&engine.as_str()) {
            return Err(StoreError::invalid(format!("unknown engine {engine}")));
        }
        let genre_pack = req_text(args, "genre_pack", MAX_TEXT_CHARS)?;
        if !GENRE_PACKS.contains(&genre_pack.as_str()) {
            return Err(StoreError::invalid(format!(
                "unknown genre_pack {genre_pack}"
            )));
        }
        let project_id = match args.get("project_id") {
            Some(id) => valid_id(id.as_str().unwrap_or(""))?,
            None => slugify(&name)?,
        };
        let secondary = secondary_packs(args, &genre_pack)?;
        let canon = canon_facts(args.get("canon"))?;
        let genesis = genesis_block(args, &project_id)?;
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let file = self.project_file(&project_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("project {project_id} already exists"),
            ));
        }
        let record = json!({
            "record_type": "meister_project",
            "schema_version": 1,
            "project_id": project_id,
            "name": name,
            "engine": engine,
            "genre_pack": genre_pack,
            "secondary_genre_packs": secondary,
            "status": "scaffolded",
            "envelope": envelope,
            "canon": canon,
            "genesis": genesis,
            "created_by_tool": "meister_project_create",
            "server_version": env!("CARGO_PKG_VERSION"),
        });
        let body = json!({
            "project_id": project_id,
            "engine": engine,
            "genre_pack": genre_pack,
            "secondary_genre_packs": record["secondary_genre_packs"],
            "canon_fact_count": record["canon"].as_array().map_or(0, Vec::len),
            "status": "scaffolded",
            "project_path": self.project_dir(&project_id).display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_project_inspect`: one project's record, with the
    /// cast and canon counts computed from the files on disk.
    pub fn inspect_project(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let record = self.read_project(&project_id)?;
        let cast = self.read_cast_records(&project_id)?;
        Ok(json!({
            "project_id": project_id,
            "name": record["name"],
            "engine": record["engine"],
            "genre_pack": record["genre_pack"],
            "secondary_genre_packs": record["secondary_genre_packs"],
            "origin_lane": record["envelope"]["origin_lane"],
            "content_label": record["envelope"]["content_label"],
            "status": record["status"],
            "cast_count": cast.len(),
            "genesis": self.genesis_summary(&project_id, &record),
            "lifecycle": self.project_lifecycle(&project_id)?,
            "canon_fact_count": record["canon"].as_array().map_or(0, Vec::len),
            "project_path": self.project_dir(&project_id).display().to_string(),
        }))
    }

    /// Board tallies for the MCP Apps project + canon board:
    /// scene, defect, and verdict counts for one project, read at
    /// board-render time. Counts only — no record bodies leave
    /// the store through this path.
    pub fn board_tallies(&self, project_id: &str) -> StoreResult<Value> {
        let scenes = self.read_family_records(project_id, "scenes")?;
        let defects = self.read_family_records(project_id, "defects")?;
        let verdicts = self.read_family_records(project_id, "verdicts")?;
        let mut rulings = std::collections::BTreeMap::<String, usize>::new();
        for (_, record) in &verdicts {
            if let Some(ruling) = record["ruling"].as_str() {
                *rulings.entry(ruling.to_string()).or_default() += 1;
            }
        }
        Ok(json!({
            "scene_count": scenes.len(),
            "defect_count": defects.len(),
            "verdict_count": verdicts.len(),
            "verdict_rulings": rulings,
        }))
    }

    /// `meister_project_list`: bounded, cursor-paginated, sorted
    /// by project id so pages are stable.
    pub fn list_projects(&self, args: &Value) -> StoreResult<Value> {
        let limit = match args.get("limit") {
            None | Some(Value::Null) => 25usize,
            Some(v) => {
                let n = v
                    .as_u64()
                    .ok_or_else(|| StoreError::invalid("limit must be an integer"))?;
                usize::try_from(n)
                    .ok()
                    .filter(|n| (1..=100).contains(n))
                    .ok_or_else(|| StoreError::invalid("limit must be within 1..=100"))?
            }
        };
        let cursor = match args.get("cursor") {
            None | Some(Value::Null) => None,
            Some(v) => Some(valid_id(v.as_str().unwrap_or(""))?),
        };
        let mut ids = self.project_ids()?;
        if let Some(cursor) = &cursor {
            ids.retain(|id| id > cursor);
        }
        let page: Vec<String> = ids.iter().take(limit).cloned().collect();
        let next_cursor = if ids.len() > limit {
            page.last().cloned()
        } else {
            None
        };
        let mut projects = Vec::with_capacity(page.len());
        for id in &page {
            let record = self.read_project(id)?;
            projects.push(json!({
                "project_id": id,
                "name": record["name"],
                "engine": record["engine"],
                "genre_pack": record["genre_pack"],
                "status": record["status"],
            }));
        }
        Ok(json!({
            "projects": projects,
            "count": projects.len(),
            "next_cursor": next_cursor,
        }))
    }

    // ---------------------------------------------------------------
    // Group 2 — cast and canon
    // ---------------------------------------------------------------

    /// `meister_cast_add`: add one identity record, born
    /// `candidate`. The identity is validated against the canon
    /// governance rules before anything is written.
    pub fn add_cast(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_add_cast(args))
    }

    pub(super) fn plan_add_cast(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        self.read_project(&project_id)?;
        let identity = args
            .get("identity")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("identity must be an object"))?;
        validate_identity(identity)?;
        let file = self.cast_file(&project_id, &character_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("character {character_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_cast_member",
            "schema_version": 1,
            "project_id": project_id,
            "character_id": character_id,
            "status": "candidate",
            "envelope": envelope,
            "identity": identity,
            "identity_lock": Value::Null,
        });
        let body = json!({
            "project_id": project_id,
            "character_id": character_id,
            "status": "candidate",
            "governing_reference_count":
                identity["governing_references"].as_array().map_or(0, Vec::len),
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_cast_lock`: identity-lock one character (D-1410).
    /// The lock must name the canonical form and its governing
    /// reference, and carry silhouette, palette, face and body
    /// proportions, and thumbnail recognisability — each with a
    /// source artifact and its SHA-256. A locked character can be
    /// re-locked only with the identical lock; a different lock is
    /// a conflict, never a silent overwrite.
    pub fn lock_cast(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_lock_cast(args))
    }

    pub(super) fn plan_lock_cast(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        self.read_project(&project_id)?;
        let file = self.cast_file(&project_id, &character_id);
        let mut record = read_json_file(&file)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("character {character_id} not found in {project_id}"),
            )
        })?;
        let lock = args
            .get("lock")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("lock must be an object"))?;
        validate_lock(lock, &record["identity"])?;
        self.assert_not_frozen(&project_id, &record)?;
        let lock_hash = sha256_hex(canonical_json(lock).as_bytes());
        if let Some(existing) = record.get("identity_lock").filter(|v| !v.is_null()) {
            if existing["lock_hash"].as_str() == Some(lock_hash.as_str()) {
                return Ok(Planned {
                    write: None,
                    body: lock_body(&project_id, &character_id, &file, &lock_hash),
                });
            }
            return Err(StoreError::new(
                "identity_lock_conflict",
                format!(
                    "character {character_id} is already locked under a different lock; \
                     a changed lock needs a new canon ruling, not an overwrite"
                ),
            ));
        }
        let mut stored_lock = lock.clone();
        stored_lock["lock_hash"] = json!(lock_hash);
        stored_lock["locked_by_tool"] = json!("meister_cast_lock");
        record["identity_lock"] = stored_lock;
        record["status"] = json!("identity_locked");
        let body = lock_body(&project_id, &character_id, &file, &lock_hash);
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_canon_check`: the canon census, computed from the
    /// files. Succeeds only when it is current and carries zero
    /// unverified claims. Otherwise the full census rides the
    /// refusal: `census_stale` when the census does not describe
    /// the project's present state, else `canon_unverified`.
    ///
    /// `prior_state_hash` (optional) is the `state_hash` recorded
    /// by a census the caller already holds. If the project has
    /// moved on from it, that census is stale. Staleness outranks
    /// unverified claims in the code returned: the caller's frame
    /// of reference is wrong before any single claim is. The body
    /// carries both facts either way.
    /// `meister_system_define`: author one game-systems record
    /// (SYS-02..07). The spec is validated per kind before
    /// anything is written; the record is born `candidate` in
    /// the project's `systems/` family. Redefinition is a
    /// conflict, never an overwrite.
    pub fn define_system(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_system(args))
    }

    pub(super) fn plan_define_system(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let system_id = arg_id(args, "system_id")?;
        let project = self.read_project(&project_id)?;
        let kind = req_text(args, "kind", MAX_ID_CHARS)?;
        let is_pack = kind == pack::PACK_SYSTEM_KIND;
        if !is_pack && !SYSTEM_KINDS.contains(&kind.as_str()) {
            return Err(StoreError::invalid(format!("unknown system kind {kind}")));
        }
        let spec = args
            .get("spec")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("spec must be an object"))?;
        let pack_kind = match (is_pack, args.get("pack_kind")) {
            (true, _) => Some(req_text(args, "pack_kind", MAX_ID_CHARS)?),
            (false, None) => None,
            (false, Some(_)) => {
                return Err(StoreError::invalid(format!(
                    "pack_kind is only for kind {}; {kind} is a core system kind",
                    pack::PACK_SYSTEM_KIND
                )));
            }
        };
        match &pack_kind {
            Some(pack_kind) => self.validate_pack_record(&project_id, &project, pack_kind, spec)?,
            None => {
                let flags = self.declared_flags(&project_id)?;
                validate_system_spec(&kind, spec, &flags)?;
            }
        }
        let file = self.system_file(&project_id, &system_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("system {system_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let mut record = json!({
            "record_type": "meister_system",
            "schema_version": 1,
            "project_id": project_id,
            "system_id": system_id,
            "kind": kind,
            "status": "candidate",
            "envelope": envelope,
            "spec": spec,
        });
        if let Some(pack_kind) = pack_kind {
            record["pack_kind"] = json!(pack_kind);
        }
        let body = json!({
            "project_id": project_id,
            "system_id": system_id,
            "kind": kind,
            "status": "candidate",
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// RPG-01 — the live call path of pack selection (PK-01). The
    /// project's own primary and secondary genre packs select which
    /// pack kinds exist for it; the selected kind's validator runs
    /// against `spec`, and its `ref` fields resolve against the
    /// project's `systems/` family: a core system record by `kind`,
    /// a pack record by `pack_kind`. Pure: nothing is written here.
    pub(super) fn validate_pack_record(
        &self,
        project_id: &str,
        project: &Value,
        pack_kind: &str,
        spec: &Value,
    ) -> StoreResult<()> {
        let to_store = |e: pack::PackError| StoreError::new(e.code, e.message);
        let registry = pack::Registry::compiled()
            .map_err(|e| StoreError::new("pack_catalog_invalid", e.to_string()))?;
        let primary = project["genre_pack"].as_str().unwrap_or_default();
        let secondaries: Vec<&str> = project["secondary_genre_packs"]
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let selection = registry.select(primary, &secondaries).map_err(to_store)?;
        let systems = self.read_system_records(project_id)?;
        let resolves = |target: &str, id: &str| {
            systems.iter().any(|(_, r)| {
                r["system_id"].as_str() == Some(id)
                    && match r["kind"].as_str() {
                        Some(pack::PACK_SYSTEM_KIND) => r["pack_kind"].as_str() == Some(target),
                        other => other == Some(target),
                    }
            })
        };
        selection
            .validate(pack_kind, spec, &resolves)
            .map_err(to_store)
    }

    /// The project's system records as (relative path, record),
    /// sorted by path: the census's view of the `systems/` family.
    pub(super) fn read_system_records(
        &self,
        project_id: &str,
    ) -> StoreResult<Vec<(String, Value)>> {
        self.read_family_records(project_id, "systems")
    }

    /// One record family's records as (relative path, record),
    /// sorted by path.
    pub(super) fn read_family_records(
        &self,
        project_id: &str,
        family: &str,
    ) -> StoreResult<Vec<(String, Value)>> {
        let dir = self.project_dir(project_id).join(family);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(StoreError::io(format!("cannot list {family}: {e}")));
            }
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("{family} entry: {e}")))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if records.len() >= MAX_CAST_PER_PROJECT {
                return Err(StoreError::io(
                    "a record family exceeds the per-project bound",
                ));
            }
            if let Some(record) = read_json_file(&path)? {
                let name = entry.file_name().to_string_lossy().into_owned();
                records.push((format!("{family}/{name}"), record));
            }
        }
        records.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(records)
    }

    /// Every flag id declared by the project's `flags` systems:
    /// the namespace state-machine guards and schedule events
    /// must name (SYS-03, SYS-06).
    pub(super) fn declared_flags(&self, project_id: &str) -> StoreResult<BTreeSet<String>> {
        let mut flags = BTreeSet::new();
        for (_, record) in self.read_system_records(project_id)? {
            if record["kind"].as_str() != Some("flags") {
                continue;
            }
            if let Some(list) = record["spec"]["flags"].as_array() {
                for flag in list {
                    if let Some(id) = flag["id"].as_str() {
                        flags.insert(id.to_string());
                    }
                }
            }
        }
        Ok(flags)
    }

    /// `meister_scene_define` (SYS-08): author one scene graph
    /// record into the project's `scenes/` family, born
    /// `candidate`. Define checks the graph's shape (nodes with
    /// unique valid ids, edge/link endpoints as strings); the
    /// structural verdict is `meister_scene_validate`'s job.
    pub fn define_scene(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_scene(args))
    }

    pub(super) fn plan_define_scene(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let scene_id = arg_id(args, "scene_id")?;
        self.read_project(&project_id)?;
        let graph = args
            .get("graph")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("graph must be an object"))?;
        scene_graph_shape(graph)?;
        // STAGE-01: an optional stage block carries the ruled
        // STAGE scene idiom (part tables, camera rig, room
        // composition). Define checks its shape only; the idiom
        // verdict is `meister_scene_validate`'s job, exactly as
        // the graph's structural verdict is.
        let stage = match args.get("stage") {
            None => None,
            Some(value) => {
                if !value.is_object() {
                    return Err(StoreError::invalid_record("stage must be an object"));
                }
                stage_shape(value)?;
                Some(value.clone())
            }
        };
        // TIMING-01: an optional timing_reference block binds
        // an audio file by path + SHA-256 with a named marker
        // map, as scene metadata. Define checks its shape only;
        // the live hash verdict is `meister_scene_validate`'s
        // job, exactly as the stage idiom's verdict is. The
        // declared digest is stored lowercased (the canonical
        // digest form, as asset intake stores it).
        let timing_reference = match args.get("timing_reference") {
            None => None,
            Some(value) => {
                if !value.is_object() {
                    return Err(StoreError::invalid_record(
                        "timing_reference must be an object",
                    ));
                }
                timing_reference_shape(value)?;
                let mut normalized = value.clone();
                if let Some(sha) = normalized["audio"]["sha256"].as_str() {
                    normalized["audio"]["sha256"] = json!(sha.to_lowercase());
                }
                Some(normalized)
            }
        };
        let file = self.scene_file(&project_id, &scene_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("scene {scene_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let mut record = json!({
            "record_type": "meister_scene",
            "schema_version": 1,
            "project_id": project_id,
            "scene_id": scene_id,
            "status": "candidate",
            "envelope": envelope,
            "graph": graph,
        });
        if let Some(stage) = stage {
            record["stage"] = stage;
        }
        if let Some(timing_reference) = timing_reference {
            record["timing_reference"] = timing_reference;
        }
        let body = json!({
            "project_id": project_id,
            "scene_id": scene_id,
            "status": "candidate",
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_scene_validate` (SYS-08): the structural verdict
    /// over a stored scene — SYS-01 checks plus orphan checks,
    /// returned as `{valid, refusals[]}` with one typed code per
    /// refusal. A read: it writes nothing. STAGE-01: when the
    /// record carries a stage block, the embeddedness verdict
    /// joins it — refusal-severity codes merge into `refusals`
    /// (so `valid` falls), and every stage finding, refusals and
    /// below-bar rows alike, is reported in `stage_findings`
    /// with its row, severity, and measured values.
    pub fn validate_scene(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let scene_id = arg_id(args, "scene_id")?;
        self.read_project(&project_id)?;
        let file = self.scene_file(&project_id, &scene_id);
        let record = read_json_file(&file)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("scene {scene_id} not found in {project_id}"),
            )
        })?;
        let mut refusals = scene_refusals(&record["graph"]);
        let stage = record.get("stage").map(|s| stage_verdict(s, &scene_id));
        if let Some(stage) = &stage {
            refusals.extend(stage.refusal_codes.iter().cloned());
        }
        // TIMING-01: a record carrying a timing_reference block
        // earns the timing verdict the same way — refusal codes
        // merge into `refusals`, and the measured findings
        // (declared vs actual digest, byte count, marker census)
        // land in `timing_findings`.
        let timing = record
            .get("timing_reference")
            .map(|t| self.timing_verdict(&project_id, t));
        if let Some(timing) = &timing {
            refusals.extend(timing.refusal_codes.iter().map(|c| c.to_string()));
        }
        let mut verdict = json!({
            "scene_id": scene_id,
            "valid": refusals.is_empty(),
            "refusals": refusals,
        });
        if let Some(stage) = stage {
            verdict["stage_findings"] = json!(stage.findings);
        }
        if let Some(timing) = timing {
            verdict["timing_findings"] = json!(timing.findings);
        }
        Ok(verdict)
    }

    /// `meister_scene_timing_get` (TIMING-01): the consumption
    /// contract for the viseme bake — the scene's timing
    /// reference read back as a `meister-timing-map/1` document:
    /// the audio reference (path as authored, resolved path,
    /// SHA-256, byte count) and the marker map at the exact
    /// millisecond offsets it was authored at. The file's bytes
    /// are re-hashed at read: a missing file or a digest
    /// mismatch is a typed refusal (the timing verdict's first
    /// code, every code named in the message), never a silent
    /// retime. The file is hashed, never decoded or played:
    /// the AUDIO SILENCE RULE binds this surface absolutely.
    pub fn get_scene_timing(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let scene_id = arg_id(args, "scene_id")?;
        self.read_project(&project_id)?;
        let file = self.scene_file(&project_id, &scene_id);
        let record = read_json_file(&file)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("scene {scene_id} not found in {project_id}"),
            )
        })?;
        let reference = record.get("timing_reference").ok_or_else(|| {
            StoreError::new(
                "timing_reference_absent",
                format!("scene {scene_id} carries no timing reference"),
            )
        })?;
        let timing = self.timing_verdict(&project_id, reference);
        if let Some(code) = timing.refusal_codes.first() {
            return Err(StoreError::new(
                code,
                format!(
                    "scene {scene_id}: timing reference check failed ({})",
                    timing.refusal_codes.join(", ")
                ),
            ));
        }
        Ok(json!({
            "scene_id": scene_id,
            "format": "meister-timing-map/1",
            "audio": {
                "path": reference["audio"]["path"],
                "resolved_path": timing.resolved_path,
                "sha256": reference["audio"]["sha256"],
                "bytes": timing.audio_bytes,
            },
            "markers": reference["markers"],
            "hash_verified": true,
        }))
    }

    /// The TIMING-01 verdict over one stored timing reference:
    /// structural re-checks (a record may have been authored
    /// behind the server's back) plus the live reference check —
    /// the named audio file is read and hashed, and its digest
    /// must equal the recorded one. Relative paths resolve
    /// against the project directory; absolute paths stand as
    /// authored. Findings carry the measured values either way.
    pub(super) fn timing_verdict(&self, project_id: &str, reference: &Value) -> TimingVerdict {
        let mut verdict = TimingVerdict::new();
        let audio = reference.get("audio");
        let path = audio
            .and_then(|a| a.get("path"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let declared = audio
            .and_then(|a| a.get("sha256"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let shape_ok = reference.is_object()
            && !path.is_empty()
            && declared.len() == 64
            && declared.chars().all(|c| c.is_ascii_hexdigit());
        if !shape_ok {
            verdict.refuse("timing_reference_malformed");
        }
        // The audio row: resolve, read, hash — or name why not.
        let resolved = if Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else {
            self.project_dir(project_id).join(path)
        };
        verdict.resolved_path = resolved.display().to_string();
        let (audio_status, actual_sha256, audio_bytes) = if !shape_ok {
            ("malformed", None, None)
        } else {
            match fs::read(&resolved) {
                Err(_) => {
                    verdict.refuse("timing_reference_file_missing");
                    ("missing", None, None)
                }
                Ok(data) => {
                    let count = data.len() as u64;
                    if data.len() > MAX_TIMING_AUDIO_BYTES {
                        verdict.refuse("timing_reference_too_large");
                        ("too_large", None, Some(count))
                    } else {
                        let digest = sha256_hex(&data);
                        if digest == declared {
                            ("verified", Some(digest), Some(count))
                        } else {
                            verdict.refuse("timing_reference_hash_mismatch");
                            ("mismatch", Some(digest), Some(count))
                        }
                    }
                }
            }
        };
        verdict.audio_bytes = audio_bytes;
        verdict.findings.push(json!({
            "row": "audio",
            "status": audio_status,
            "path": path,
            "resolved_path": verdict.resolved_path,
            "declared_sha256": declared,
            "actual_sha256": actual_sha256,
            "bytes": audio_bytes,
        }));
        // The markers row: names unique, kinds in the
        // vocabulary, offsets bounded integers — re-checked
        // here, not trusted from define.
        let mut problems: Vec<&'static str> = Vec::new();
        let mut note_problem = |code: &'static str| {
            if !problems.contains(&code) {
                problems.push(code);
            }
        };
        let mut marker_count = 0usize;
        match reference.get("markers").and_then(Value::as_array) {
            Some(markers) => {
                marker_count = markers.len();
                if marker_count > MAX_TIMING_MARKERS {
                    note_problem("timing_marker_malformed");
                }
                let mut names = BTreeSet::new();
                for marker in markers {
                    if !marker.is_object() {
                        note_problem("timing_marker_malformed");
                        continue;
                    }
                    match marker.get("name").and_then(Value::as_str) {
                        Some(name)
                            if !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS =>
                        {
                            if !names.insert(name) {
                                note_problem("timing_marker_duplicate_name");
                            }
                        }
                        _ => note_problem("timing_marker_malformed"),
                    }
                    match marker.get("kind").and_then(Value::as_str) {
                        Some(kind) if TIMING_MARKER_KINDS.contains(&kind) => {}
                        _ => note_problem("timing_marker_kind_unknown"),
                    }
                    match marker.get("offset_ms").and_then(Value::as_i64) {
                        Some(ms) if (0..=MAX_TIMING_OFFSET_MS).contains(&ms) => {}
                        _ => note_problem("timing_marker_offset_invalid"),
                    }
                }
            }
            None => note_problem("timing_marker_malformed"),
        }
        for code in &problems {
            verdict.refuse(code);
        }
        let marker_status = if problems.is_empty() {
            "ok"
        } else {
            "problems"
        };
        verdict.findings.push(json!({
            "row": "markers",
            "status": marker_status,
            "count": marker_count,
            "problems": problems,
        }));
        verdict
    }

    /// `meister_level_compose` (SYS-09): author one level
    /// record into the project's `levels/` family, born
    /// `candidate`. The layout must satisfy the descent law
    /// (D-1659, transcribed in `validate_descent_layout`); the
    /// narrative half (NAR-04) resolves the layout's chamber
    /// compositions and encounters against the project's scenes,
    /// dialogues, and systems, refusing dangling references.
    /// (An earlier version of this comment claimed the narrative
    /// fields refuse until Rung 3; NAR-04 landed them and the
    /// claim was stale — corrected 2026-12-01.)
    pub fn compose_level(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_compose_level(args))
    }

    pub(super) fn plan_compose_level(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let level_id = arg_id(args, "level_id")?;
        self.read_project(&project_id)?;
        let layout = args
            .get("layout")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("layout must be an object"))?;
        let triggers = match args.get("triggers") {
            None => Vec::new(),
            Some(value) => value
                .as_array()
                .cloned()
                .ok_or_else(|| StoreError::invalid_record("triggers must be an array"))?,
        };
        let mut dag_ids: BTreeSet<String> = BTreeSet::new();
        let mut minigame_ids: BTreeSet<String> = BTreeSet::new();
        for (_, record) in self.read_system_records(&project_id)? {
            match record["kind"].as_str() {
                Some("progression_dag") => {
                    if let Some(id) = record["system_id"].as_str() {
                        dag_ids.insert(id.to_string());
                    }
                }
                Some("minigame") => {
                    if let Some(id) = record["system_id"].as_str() {
                        minigame_ids.insert(id.to_string());
                    }
                }
                _ => {}
            }
        }
        let floor_count = validate_descent_layout(layout, &dag_ids, &minigame_ids)?;
        validate_level_narrative(self, &project_id, layout, &triggers)?;
        validate_chamber_scenes(self, &project_id, &level_id, layout)?;
        let file = self.level_file(&project_id, &level_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("level {level_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let level_flags = self.declared_flags(&project_id)?;
        let unlock = validate_unlock(args, &level_flags)?;
        let record = json!({
            "record_type": "meister_level",
            "schema_version": 1,
            "project_id": project_id,
            "level_id": level_id,
            "status": "candidate",
            "unit_state": "ungated",
            "unlock": unlock,
            "envelope": envelope,
            "layout": layout,
            "triggers": triggers,
        });
        let body = json!({
            "project_id": project_id,
            "level_id": level_id,
            "status": "candidate",
            "floor_count": floor_count,
            "record_path": file.display().to_string(),
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    // ---------------------------------------------------------------
    // Group 3 — typed data tables (the CastleDB-shape layer;
    // validation and export live in crates/tables-core)
    // ---------------------------------------------------------------

    /// `meister_tables_define`: validate a typed data-table
    /// document with tables-core and store it. An invalid document
    /// is refused with the validator's named codes and nothing is
    /// stored; a second define of the same id is a conflict.
    pub fn define_tables(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_tables(args))
    }

    pub(super) fn plan_define_tables(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let tables_id = arg_id(args, "tables_id")?;
        self.read_project(&project_id)?;
        let tables = args
            .get("tables")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("tables must be an object"))?
            .clone();
        let report = match tables_core::validate(&tables) {
            Ok(report) => report,
            Err(violations) => {
                let codes: Vec<String> = violations
                    .iter()
                    .map(|v| format!("{}: {}", v.code, v.message))
                    .collect();
                return Err(StoreError::new(
                    "invalid_record",
                    format!(
                        "tables document refused: {} violation(s): {}",
                        codes.len(),
                        codes.join("; ")
                    ),
                ));
            }
        };
        let file = self.tables_file(&project_id, &tables_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("tables {tables_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_tables",
            "schema_version": 1,
            "project_id": project_id,
            "tables_id": tables_id,
            "format": tables_core::FORMAT,
            "status": "defined",
            "envelope": envelope,
            "tables": tables,
        });
        let body = json!({
            "tables_id": tables_id,
            "sheets": report.sheets,
            "rows": report.rows,
            "valid": true,
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_tables_validate`: re-run the tables-core validator
    /// over the stored document. Read-only.
    pub fn validate_tables(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let tables_id = arg_id(args, "tables_id")?;
        self.read_project(&project_id)?;
        let record =
            read_json_file(&self.tables_file(&project_id, &tables_id))?.ok_or_else(|| {
                StoreError::new(
                    "not_found",
                    format!("tables {tables_id} not found in {project_id}"),
                )
            })?;
        match tables_core::validate(&record["tables"]) {
            Ok(report) => Ok(json!({
                "tables_id": tables_id,
                "sheets": report.sheets,
                "rows": report.rows,
                "valid": true,
            })),
            Err(violations) => {
                let codes: Vec<String> = violations
                    .iter()
                    .map(|v| format!("{}: {}", v.code, v.message))
                    .collect();
                Err(StoreError::new(
                    "invalid_record",
                    format!(
                        "stored tables document fails validation: {}",
                        codes.join("; ")
                    ),
                ))
            }
        }
    }

    /// `meister_tables_export`: produce the deterministic export of
    /// a stored document and store it as a record carrying the
    /// export's SHA-256 and the export document itself.
    pub fn export_tables(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_export_tables(args))
    }

    pub(super) fn plan_export_tables(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let tables_id = arg_id(args, "tables_id")?;
        self.read_project(&project_id)?;
        let record =
            read_json_file(&self.tables_file(&project_id, &tables_id))?.ok_or_else(|| {
                StoreError::new(
                    "not_found",
                    format!("tables {tables_id} not found in {project_id}"),
                )
            })?;
        let refuse = |violations: Vec<tables_core::TableError>| {
            let codes: Vec<String> = violations
                .iter()
                .map(|v| format!("{}: {}", v.code, v.message))
                .collect();
            StoreError::new(
                "invalid_record",
                format!(
                    "stored tables document no longer validates: {}",
                    codes.join("; ")
                ),
            )
        };
        let report = tables_core::validate(&record["tables"]).map_err(refuse)?;
        let text = tables_core::export(&record["tables"]).map_err(refuse)?;
        let sha256 = tables_core::sha256_hex(text.as_bytes());
        let export: Value = serde_json::from_str(&text)
            .map_err(|e| StoreError::io(format!("export reparse failed: {e}")))?;
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let export_record = json!({
            "record_type": "meister_tables_export",
            "schema_version": 1,
            "project_id": project_id,
            "tables_id": tables_id,
            "format": tables_core::EXPORT_FORMAT,
            "sha256": sha256,
            "status": "exported",
            "envelope": envelope,
            "export": export,
        });
        let body = json!({
            "tables_id": tables_id,
            "sha256": sha256,
            "sheets": report.sheets,
            "rows": report.rows,
            "export": export,
        });
        Ok(Planned {
            write: Some((
                self.tables_export_file(&project_id, &tables_id),
                export_record,
            )),
            body,
        })
    }

    /// `meister_dialogue_author` (NAR-01).
    pub fn author_dialogue(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_author_dialogue(args))
    }

    /// `meister_dialogue_import_ink` (VN-2): import one dialogue
    /// from an ink-JSON interchange document. The knot named by
    /// `dialogue_id` becomes an authored dialogue through the
    /// exact validation `meister_dialogue_author` applies — the
    /// interchange is a transport, never a canon home.
    pub fn import_ink_dialogue(&self, args: &Value) -> StoreResult<Value> {
        let dialogue_id = arg_id(args, "dialogue_id")?;
        let ink = args.get("ink").ok_or_else(|| {
            StoreError::invalid_record("ink must be an ink-JSON interchange document")
        })?;
        let dialogues = crate::ink::ink_json_to_dialogues(ink)
            .map_err(|e| StoreError::new(e.code, e.message))?;
        let lines = dialogues
            .into_iter()
            .find(|(id, _)| id == &dialogue_id)
            .map(|(_, lines)| lines)
            .ok_or_else(|| {
                StoreError::new(
                    "ink_knot_unknown",
                    format!("the document holds no knot named {dialogue_id}"),
                )
            })?;
        let mut author_args = args.clone();
        author_args["lines"] = Value::Array(lines);
        self.author_dialogue(&author_args)
    }

    pub(super) fn plan_author_dialogue(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let dialogue_id = arg_id(args, "dialogue_id")?;
        self.read_project(&project_id)?;
        let lines = args
            .get("lines")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StoreError::invalid_record("lines must be an array of structured line objects")
            })?
            .clone();
        let flags = self.declared_flags(&project_id)?;
        validate_dialogue_lines(self, &project_id, &lines, &flags)?;
        let unlock = validate_unlock(args, &flags)?;
        let file = self.narrative_file(&project_id, &dialogue_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("dialogue {dialogue_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let line_count = lines.len();
        let record = json!({
            "record_type": "meister_dialogue",
            "schema_version": 1,
            "project_id": project_id,
            "dialogue_id": dialogue_id,
            "envelope": envelope,
            "status": "candidate",
            "unit_state": "ungated",
            "unlock": unlock,
            "lines": lines,
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({"dialogue_id": dialogue_id, "line_count": line_count}),
        })
    }

    /// `meister_dialogue_get` (NAR-01): read one dialogue back.
    pub fn get_dialogue(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let dialogue_id = arg_id(args, "dialogue_id")?;
        self.read_project(&project_id)?;
        let file = self.narrative_file(&project_id, &dialogue_id);
        let raw = fs::read_to_string(&file).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("dialogue {dialogue_id} not found in {project_id}"),
            )
        })?;
        let record: Value = serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("dialogue record: {e}")))?;
        if record.get("record_type").and_then(Value::as_str) != Some("meister_dialogue") {
            return Err(StoreError::new(
                "not_found",
                format!("{dialogue_id} is not a dialogue record"),
            ));
        }
        Ok(json!({
            "dialogue_id": dialogue_id,
            "lines": record["lines"].clone(),
        }))
    }

    /// `meister_reaction_set` (NAR-02): whole-body reaction
    /// detail for one emotion of one character. The character
    /// must be identity-locked first (D-1410).
    pub fn set_reaction(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_set_reaction(args))
    }

    pub(super) fn plan_set_reaction(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        let emotion = arg_id(args, "emotion")?;
        let posture = req_text(args, "posture", MAX_TEXT_CHARS)?;
        let gesture = req_text(args, "gesture", MAX_TEXT_CHARS)?;
        let stance = req_text(args, "stance", MAX_TEXT_CHARS)?;
        self.read_project(&project_id)?;
        let cast_file = self.cast_file(&project_id, &character_id);
        let raw = fs::read_to_string(&cast_file).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("character {character_id} not found in {project_id}"),
            )
        })?;
        let cast: Value = serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("cast record: {e}")))?;
        if cast.get("identity_lock").is_none_or(Value::is_null) {
            return Err(StoreError::new(
                "identity_unlocked",
                format!(
                    "character {character_id} is not identity-locked;                      reaction detail work waits for the lock (D-1410)"
                ),
            ));
        }
        let name = format!("reaction-{character_id}-{emotion}");
        let file = self.narrative_file(&project_id, &name);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("reaction {emotion} for {character_id} already exists"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_reaction",
            "schema_version": 1,
            "project_id": project_id,
            "character_id": character_id,
            "emotion": emotion,
            "envelope": envelope,
            "posture": posture,
            "gesture": gesture,
            "stance": stance,
            "conditions": args.get("conditions").cloned().unwrap_or(json!({})),
            "status": "candidate",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "character_id": character_id,
                "emotion": emotion,
                "status": "candidate",
            }),
        })
    }

    /// `meister_story_define` (NAR-03).
    pub fn define_story(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_story(args))
    }

    pub(super) fn plan_define_story(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let arc_id = arg_id(args, "arc_id")?;
        self.read_project(&project_id)?;
        let beats = args
            .get("beats")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::invalid_record("beats must be an array"))?
            .clone();
        let flags = self.declared_flags(&project_id)?;
        validate_story_beats(self, &project_id, &beats, &flags)?;
        let unlock = validate_unlock(args, &flags)?;
        let file = self.narrative_file(&project_id, &arc_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("story arc {arc_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let beat_count = beats.len();
        let record = json!({
            "record_type": "meister_story_arc",
            "schema_version": 1,
            "project_id": project_id,
            "arc_id": arc_id,
            "envelope": envelope,
            "status": "candidate",
            "unit_state": "ungated",
            "unlock": unlock,
            "beats": beats,
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({"arc_id": arc_id, "beat_count": beat_count}),
        })
    }

    /// `meister_playtest_generate` (NAR-06): a deterministic,
    /// bounded traversal of one authored graph (a dialogue or
    /// a story arc). Playthroughs are the distinct
    /// root-to-ending paths; endings never reached are
    /// reported by id — coverage is never asserted beyond
    /// what the traversal observed. A node already on the
    /// current path ends that branch (cycles cannot loop).
    /// Bounds: at most 10,000 playthroughs and 4,096 steps
    /// per path; a bound hit is reported with the coverage
    /// gathered so far. A graph over the node bound is
    /// refused before traversal (`playtest_bound_exceeded`).
    /// Mark a traversed unit gated with the run that gated
    /// it (FRZ-03). A sealed unit does not transition; an
    /// already-gated unit keeps its first run id.
    pub(super) fn mark_unit_gated(
        &self,
        project_id: &str,
        graph_ref: &str,
        run_id: &str,
    ) -> StoreResult<()> {
        let file = self.narrative_file(project_id, graph_ref);
        let run_id = run_id.to_string();
        self.mutate(|| {
            let raw =
                fs::read_to_string(&file).map_err(|e| StoreError::io(format!("read unit: {e}")))?;
            let mut record: Value = serde_json::from_str(&raw)
                .map_err(|e| StoreError::invalid_record(format!("unit record: {e}")))?;
            if record["unit_state"].as_str() == Some("gated") {
                return Ok(Planned {
                    write: None,
                    body: json!({}),
                });
            }
            record["unit_state"] = json!("gated");
            record["gated_run_id"] = json!(run_id);
            Ok(Planned {
                write: Some((file.clone(), record)),
                body: json!({}),
            })
        })?;
        Ok(())
    }

    pub fn generate_playtest(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let graph_ref = arg_id(args, "graph_ref")?;
        self.read_project(&project_id)?;
        let file = self.narrative_file(&project_id, &graph_ref);
        let raw = fs::read_to_string(&file).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("graph {graph_ref} not found in {project_id}"),
            )
        })?;
        let record: Value = serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("graph record: {e}")))?;
        let nodes = match record["record_type"].as_str() {
            Some("meister_dialogue") => dialogue_nodes(&record),
            Some("meister_story_arc") => story_nodes(&record),
            _ => {
                return Err(StoreError::new(
                    "not_found",
                    format!("{graph_ref} is not a dialogue or story arc"),
                ));
            }
        };
        if nodes.len() > crate::graph::MAX_NODES {
            return Err(StoreError::new(
                "playtest_bound_exceeded",
                format!(
                    "graph has {} nodes; the bound is {}",
                    nodes.len(),
                    crate::graph::MAX_NODES
                ),
            ));
        }
        if nodes.is_empty() {
            return Err(StoreError::invalid_record("the graph has no nodes"));
        }
        let index: std::collections::HashMap<&str, usize> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let mut endings_reached: Vec<String> = Vec::new();
        let mut playthroughs = 0usize;
        let mut bound_hit = false;
        // Iterative DFS; each stack entry is (node, next edge
        // index). `path` is the current node chain; a node
        // already on it ends the branch.
        let mut path: Vec<usize> = vec![0];
        let mut cursor: Vec<usize> = vec![0];
        let mut done = false;
        while !done {
            let top = *path.last().unwrap();
            let node = &nodes[top];
            if node.ending {
                playthroughs += 1;
                if !endings_reached.contains(&node.id) {
                    endings_reached.push(node.id.clone());
                }
                if playthroughs >= 10_000 {
                    bound_hit = true;
                    break;
                }
                path.pop();
                cursor.pop();
                if path.is_empty() {
                    done = true;
                }
                continue;
            }
            let edge_idx = *cursor.last().unwrap();
            if edge_idx >= node.edges.len() || path.len() > 4096 {
                if path.len() > 4096 {
                    bound_hit = true;
                }
                path.pop();
                cursor.pop();
                if path.is_empty() {
                    done = true;
                }
                continue;
            }
            *cursor.last_mut().unwrap() += 1;
            let target = &node.edges[edge_idx];
            if let Some(&ti) = index.get(target.as_str()) {
                if path.contains(&ti) {
                    continue; // cycle: this branch ends here
                }
                path.push(ti);
                cursor.push(0);
            }
        }
        endings_reached.sort();
        let mut endings_unreached: Vec<String> = nodes
            .iter()
            .filter(|n| n.ending && !endings_reached.contains(&n.id))
            .map(|n| n.id.clone())
            .collect();
        endings_unreached.sort();
        let run_id = format!(
            "pt-{}",
            &sha256_hex(
                canonical_json(&json!({
                    "project_id": project_id,
                    "graph_ref": graph_ref,
                    "playthroughs": playthroughs,
                    "endings_reached": endings_reached,
                }))
                .as_bytes()
            )[..12]
        );
        // FRZ-03: a successful traversal gates an ungated
        // unit (a sealed unit does not transition).
        let frozen = record["envelope"]["record_id"]
            .as_str()
            .is_some_and(|id| self.is_frozen(&project_id, id));
        if !frozen && record["unit_state"].as_str() != Some("gated") {
            self.mark_unit_gated(&project_id, &graph_ref, &run_id)?;
        }
        Ok(json!({
            "project_id": project_id,
            "graph_ref": graph_ref,
            "playthroughs": playthroughs,
            "endings_reached": endings_reached.len(),
            "endings_reached_ids": endings_reached,
            "endings_unreached": endings_unreached,
            "bound_hit": bound_hit,
            "run_id": run_id,
        }))
    }

    /// Find one record in a project by its envelope
    /// record_id, scanning the project record and every
    /// record family. Returns the record.
    pub(super) fn find_record_by_id(&self, project_id: &str, record_id: &str) -> Option<Value> {
        let project = self.read_project(project_id).ok()?;
        if project["envelope"]["record_id"].as_str() == Some(record_id) {
            return Some(project);
        }
        if project["genesis"]["record_id"].as_str() == Some(record_id) {
            return Some(project["genesis"].clone());
        }
        for dir in RECORD_DIRS {
            for (_, record) in self
                .read_family_records(project_id, dir)
                .unwrap_or_default()
            {
                if record["envelope"]["record_id"].as_str() == Some(record_id) {
                    return Some(record);
                }
            }
        }
        None
    }

    /// The latest ruling standing on each subject record_id,
    /// by verdict sequence (FRZ-01/FRZ-02): later rulings
    /// supersede earlier ones, so a thaw is a later
    /// send_back or quarantine on the same subject.
    pub(super) fn latest_rulings(
        &self,
        project_id: &str,
    ) -> std::collections::BTreeMap<String, String> {
        let mut verdicts = self
            .read_family_records(project_id, "verdicts")
            .unwrap_or_default();
        verdicts.sort_by_key(|(_, v)| v["seq"].as_u64().unwrap_or(0));
        let mut map = std::collections::BTreeMap::new();
        for (_, verdict) in verdicts {
            if let (Some(ruling), Some(subjects)) =
                (verdict["ruling"].as_str(), verdict["subjects"].as_array())
            {
                for subject in subjects {
                    if let Some(id) = subject["record_id"].as_str() {
                        map.insert(id.to_string(), ruling.to_string());
                    }
                }
            }
        }
        map
    }

    /// Whether a record currently stands frozen: the latest
    /// ruling on it is `adopt` (FRZ-02).
    pub(super) fn is_frozen(&self, project_id: &str, record_id: &str) -> bool {
        self.latest_rulings(project_id)
            .get(record_id)
            .map(String::as_str)
            == Some("adopt")
    }

    /// Refuse when the given record stands frozen.
    pub(super) fn assert_not_frozen(&self, project_id: &str, record: &Value) -> StoreResult<()> {
        if let Some(record_id) = record["envelope"]["record_id"].as_str()
            && self.is_frozen(project_id, record_id)
        {
            return Err(StoreError::new(
                "frozen_record",
                format!(
                    "record {record_id} stands adopted by verdict and is frozen; \
                     a later verdict must thaw it before any edit"
                ),
            ));
        }
        Ok(())
    }

    /// Refuse when the record already stored at `file`
    /// stands frozen (the define-path half of FRZ-02: a
    /// frozen record answers frozen_record, not conflict).
    pub(super) fn refuse_if_frozen_file(&self, project_id: &str, file: &Path) -> StoreResult<()> {
        if file.exists()
            && let Ok(raw) = fs::read_to_string(file)
            && let Ok(record) = serde_json::from_str::<Value>(&raw)
        {
            self.assert_not_frozen(project_id, &record)?;
        }
        Ok(())
    }

    pub fn record_verdict(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_record_verdict(args))
    }

    /// `meister_verdict_record` (FRZ-01): record an Owner
    /// ruling on a numbered verdict pack. Each subject is
    /// pinned by record id and by the record's CURRENT
    /// canonical hash — a pack assembled against an older
    /// state of a subject is refused
    /// (`verdict_hash_mismatch`), never silently re-pointed.
    /// The server records rulings; it never authors them.
    pub(super) fn plan_record_verdict(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let pack_id = arg_id(args, "pack_id")?;
        let decision_ref = req_text(args, "decision_ref", MAX_NAME_CHARS)?;
        let ruling = req_text(args, "ruling", MAX_ID_CHARS)?;
        if !["adopt", "send_back", "quarantine"].contains(&ruling.as_str()) {
            return Err(StoreError::invalid(format!(
                "ruling must be adopt, send_back or quarantine, not {ruling}"
            )));
        }
        let subjects = args
            .get("subjects")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::invalid_record("subjects must be an array"))?;
        if subjects.is_empty() {
            return Err(StoreError::invalid_record(
                "a verdict needs at least one subject",
            ));
        }
        if subjects.len() > MAX_CHAIN_ENTRIES {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "{} subjects exceeds the bound of {MAX_CHAIN_ENTRIES}",
                    subjects.len()
                ),
            ));
        }
        self.read_project(&project_id)?;
        let mut pinned = Vec::new();
        for subject in subjects {
            let record_id = req_text(subject, "record_id", MAX_NAME_CHARS)?;
            let sha = req_text(subject, "sha256", MAX_ID_CHARS)?;
            if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(StoreError::invalid_record(format!(
                    "subject {record_id}: sha256 must be 64 hex characters"
                )));
            }
            let record = self
                .find_record_by_id(&project_id, &record_id)
                .ok_or_else(|| {
                    StoreError::new(
                        "subject_unknown",
                        format!("no record {record_id} in {project_id}"),
                    )
                })?;
            let current = record_hash(&record);
            if current != sha.to_lowercase() {
                return Err(StoreError::new(
                    "verdict_hash_mismatch",
                    format!(
                        "subject {record_id}: the pack pins {sha} but the record now hashes {current}"
                    ),
                ));
            }
            // TIMING-01: freeze validation includes the timing
            // reference check — a scene whose audio reference no
            // longer verifies is never adopted against a retimed
            // or missing file; the refusal is the timing
            // verdict's first code, with every code named.
            let timing_codes: Vec<&'static str> = match record.get("timing_reference") {
                Some(reference) if record["record_type"].as_str() == Some("meister_scene") => {
                    self.timing_verdict(&project_id, reference).refusal_codes
                }
                _ => Vec::new(),
            };
            if let Some(code) = timing_codes.first() {
                return Err(StoreError::new(
                    code,
                    format!(
                        "subject {record_id}: timing reference check failed ({})",
                        timing_codes.join(", ")
                    ),
                ));
            }
            pinned.push(json!({"record_id": record_id, "sha256": current}));
        }
        let dir = self.project_dir(&project_id).join("verdicts");
        let file = dir.join(format!("{pack_id}.json"));
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("verdict pack {pack_id} already recorded in {project_id}"),
            ));
        }
        let seq = self.read_family_records(&project_id, "verdicts")?.len() + 1;
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let notes = args.get("notes").and_then(Value::as_str).unwrap_or("");
        // QA-08: screenshot specs ride the pack as attachments
        // (a spec, never a capture); each must resolve to a
        // declared scene and one of its declared cameras.
        let screenshots = validate_screenshots(self, &project_id, args)?;
        let mut record = json!({
            "record_type": "meister_verdict",
            "schema_version": 1,
            "project_id": project_id,
            "pack_id": pack_id,
            "decision_ref": decision_ref,
            "ruling": ruling,
            "subjects": pinned,
            "notes": notes,
            "seq": seq,
            "envelope": envelope,
            "status": "recorded",
        });
        if !screenshots.is_empty() {
            record["screenshots"] = json!(screenshots);
        }
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "pack_id": pack_id,
                "ruling": ruling,
                "subjects": pinned.len(),
                "seq": seq,
            }),
        })
    }

    /// The project's lifecycle state, DERIVED at read from
    /// what the store holds (FRZ-04) — never a stored field,
    /// so no transition can occur without its event:
    /// scaffolded (project record only), authoring (content,
    /// nothing frozen, no emissions), frozen_slice (at
    /// least one subject stands adopted), emitted (at
    /// least one emission recorded).
    pub(super) fn project_lifecycle(&self, project_id: &str) -> StoreResult<String> {
        if !self
            .read_family_records(project_id, "emissions")
            .unwrap_or_default()
            .is_empty()
        {
            return Ok("emitted".to_string());
        }
        if self
            .latest_rulings(project_id)
            .values()
            .any(|r| r == "adopt")
        {
            return Ok("frozen_slice".to_string());
        }
        for dir in ["cast", "systems", "scenes", "levels", "narrative"] {
            if !self
                .read_family_records(project_id, dir)
                .unwrap_or_default()
                .is_empty()
            {
                return Ok("authoring".to_string());
            }
        }
        Ok("scaffolded".to_string())
    }

    /// Effective unit states across the project's scenes,
    /// levels, dialogues and story arcs (FRZ-03): sealed
    /// when the unit stands adopted, else its stored
    /// unit_state (default ungated).
    pub(super) fn unit_state_counts(&self, project_id: &str) -> Value {
        let rulings = self.latest_rulings(project_id);
        let mut counts = std::collections::BTreeMap::from([
            ("ungated", 0usize),
            ("gated", 0usize),
            ("sealed", 0usize),
        ]);
        for dir in ["scenes", "levels", "narrative"] {
            for (_, record) in self
                .read_family_records(project_id, dir)
                .unwrap_or_default()
            {
                if !matches!(
                    record["record_type"].as_str(),
                    Some(
                        "meister_scene"
                            | "meister_level"
                            | "meister_dialogue"
                            | "meister_story_arc"
                    )
                ) {
                    continue;
                }
                let state = match record["envelope"]["record_id"].as_str() {
                    Some(id) if rulings.get(id).map(String::as_str) == Some("adopt") => "sealed",
                    _ => match record["unit_state"].as_str() {
                        Some("gated") => "gated",
                        _ => "ungated",
                    },
                };
                *counts.get_mut(state).unwrap() += 1;
            }
        }
        json!({
            "ungated": counts["ungated"],
            "gated": counts["gated"],
            "sealed": counts["sealed"],
        })
    }

    /// `meister_emit` (EMT-01): emit frozen records through
    /// a named emitter into a directory under the configured
    /// emit root. Every validation completes before any file
    /// is written; the run then writes its files, an
    /// emit-manifest.json (one SHA-256 per file plus the
    /// subject-set hash), and an emission record in the
    /// store. A second identical emit is byte-identical. A
    /// target holding files Meister did not write is refused
    /// (`emit_conflict`). Emit never touches git.
    pub fn emit(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let emitter = req_text(args, "emitter", MAX_ID_CHARS)?;
        let out_dir_arg = req_text(args, "out_dir", MAX_PATH_CHARS)?;
        let subject_args = args
            .get("subjects")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::invalid_record("subjects must be an array"))?;
        if subject_args.is_empty() {
            return Err(StoreError::new(
                "subject_empty",
                "an emit needs at least one subject",
            ));
        }
        if subject_args.len() > MAX_CHAIN_ENTRIES {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "{} subjects exceeds the bound of {MAX_CHAIN_ENTRIES}",
                    subject_args.len()
                ),
            ));
        }
        let mut subject_ids: Vec<String> = Vec::new();
        for subject in subject_args {
            let id = subject
                .as_str()
                .ok_or_else(|| StoreError::invalid_record("subjects must be record id strings"))?;
            subject_ids.push(id.to_string());
        }
        self.read_project(&project_id)?;
        if !self.genesis_confirmed(&project_id) {
            return Err(StoreError::new(
                "defaults_unconfirmed",
                format!(
                    "project {project_id} carries a genesis block that does not stand confirmed; \
                     emit waits on the block's confirmation verdict"
                ),
            ));
        }
        if !EMITTERS.contains(&emitter.as_str()) {
            return Err(StoreError::new(
                "emitter_unknown",
                format!("no emitter named {emitter} in this build"),
            ));
        }
        let root = self.emit_root.clone().ok_or_else(|| {
            StoreError::new(
                "emit_path_refused",
                "no emit root is configured (MEISTER_EMIT_ROOT)",
            )
        })?;
        if !root.is_dir() {
            return Err(StoreError::new(
                "emit_path_refused",
                format!("emit root {} does not exist", root.display()),
            ));
        }
        let root_canon = fs::canonicalize(&root)
            .map_err(|e| StoreError::io(format!("canonicalize emit root: {e}")))?;
        // Resolve the target under the root; traversal out
        // of it is refused before anything is created.
        let out_path = PathBuf::from(&out_dir_arg);
        if out_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(StoreError::new(
                "emit_path_refused",
                "out_dir may not contain .. components",
            ));
        }
        let target = if out_path.is_absolute() {
            if !out_path.starts_with(&root_canon) {
                return Err(StoreError::new(
                    "emit_path_refused",
                    "an absolute out_dir must sit under the emit root",
                ));
            }
            out_path
        } else {
            root_canon.join(&out_path)
        };
        // Every subject resolves and stands frozen.
        let mut records: Vec<(String, Value)> = Vec::new();
        for id in &subject_ids {
            let record = self.find_record_by_id(&project_id, id).ok_or_else(|| {
                StoreError::new("subject_unknown", format!("no record {id} in {project_id}"))
            })?;
            if !self.is_frozen(&project_id, id) {
                return Err(StoreError::new(
                    "subject_unfrozen",
                    format!("subject {id} does not stand adopted; emit takes frozen records only"),
                ));
            }
            records.push((id.clone(), record));
        }
        let mut sorted_ids = subject_ids.clone();
        sorted_ids.sort();
        let set_hash = sha256_hex(
            canonical_json(&json!({"emitter": emitter, "subjects": sorted_ids})).as_bytes(),
        );
        // A target holding foreign files is refused; a
        // target holding OUR manifest for the same emitter
        // and subject set may be re-emitted identically.
        // Collect first, decide after: directory order is
        // not an input to the verdict.
        if target.is_dir() {
            let mut names: Vec<String> = Vec::new();
            let mut manifest_ok = false;
            let mut known: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            for entry in fs::read_dir(&target)
                .map_err(|e| StoreError::io(format!("read emit target: {e}")))?
            {
                let entry = entry.map_err(|e| StoreError::io(format!("emit target: {e}")))?;
                let name = entry.file_name().to_string_lossy().to_string();
                names.push(name.clone());
                if name == "emit-manifest.json" {
                    let raw = fs::read_to_string(entry.path())
                        .map_err(|e| StoreError::io(format!("read manifest: {e}")))?;
                    let manifest: Value = serde_json::from_str(&raw).map_err(|_| {
                        StoreError::new(
                            "emit_conflict",
                            "the target's emit-manifest.json is not readable as a manifest",
                        )
                    })?;
                    if manifest["subject_set_hash"].as_str() == Some(set_hash.as_str())
                        && manifest["emitter"].as_str() == Some(emitter.as_str())
                    {
                        manifest_ok = true;
                        if let Some(list) = manifest["files"].as_array() {
                            for f in list {
                                if let Some(path) = f["path"].as_str() {
                                    known
                                        .insert(path.split('/').next().unwrap_or(path).to_string());
                                }
                            }
                        }
                    }
                }
            }
            let foreign = !names.is_empty()
                && (!manifest_ok
                    || names
                        .iter()
                        .any(|n| n != "emit-manifest.json" && !known.contains(n)));
            if foreign {
                return Err(StoreError::new(
                    "emit_conflict",
                    "the target holds files Meister did not write for this emitter and subject set",
                ));
            }
        }
        let files = self.render_emission(&emitter, &project_id, &records, &set_hash)?;
        fs::create_dir_all(&target)
            .map_err(|e| StoreError::io(format!("create emit target: {e}")))?;
        let target_canon = fs::canonicalize(&target)
            .map_err(|e| StoreError::io(format!("canonicalize emit target: {e}")))?;
        if !target_canon.starts_with(&root_canon) {
            return Err(StoreError::new(
                "emit_path_refused",
                "the emit target escapes the emit root",
            ));
        }
        let mut manifest_files = Vec::new();
        for (rel, content) in &files {
            let dest = target.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| StoreError::io(format!("create emit subdir: {e}")))?;
            }
            fs::write(&dest, content)
                .map_err(|e| StoreError::io(format!("write emitted file: {e}")))?;
            manifest_files.push(json!({
                "path": rel,
                "sha256": sha256_hex(content.as_bytes()),
            }));
        }
        let manifest = json!({
            "emitter": emitter,
            "subject_set_hash": set_hash,
            "subjects": sorted_ids,
            "files": manifest_files,
        });
        fs::write(
            target.join("emit-manifest.json"),
            format!("{}\n", canonical_json(&manifest)),
        )
        .map_err(|e| StoreError::io(format!("write emit manifest: {e}")))?;
        // Record the emission in the store (idempotent per
        // subject set).
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let file_count = files.len();
        let out_display = target.display().to_string();
        let body = self.mutate(|| {
            let envelope = envelope.clone();
            let sorted_ids = sorted_ids.clone();
            let out_display = out_display.clone();
            let file = self
                .project_dir(&project_id)
                .join("emissions")
                .join(format!("emit-{}.json", &set_hash[..12]));
            if file.exists() {
                return Ok(Planned {
                    write: None,
                    body: json!({
                        "project_id": project_id,
                        "emitter": emitter,
                        "file_count": file_count,
                        "out_dir": out_display,
                        "subject_set_hash": set_hash,
                    }),
                });
            }
            let record = json!({
                "record_type": "meister_emission",
                "schema_version": 1,
                "project_id": project_id,
                "emitter": emitter,
                "subjects": sorted_ids,
                "out_dir": out_display,
                "subject_set_hash": set_hash,
                "envelope": envelope,
                "status": "emitted",
            });
            Ok(Planned {
                write: Some((file, record)),
                body: json!({
                    "project_id": project_id,
                    "emitter": emitter,
                    "file_count": file_count,
                    "out_dir": out_display,
                    "subject_set_hash": set_hash,
                }),
            })
        })?;
        Ok(body)
    }

    /// Render one emission's files (path, content) without
    /// writing anything.
    pub(super) fn render_emission(
        &self,
        emitter: &str,
        project_id: &str,
        records: &[(String, Value)],
        set_hash: &str,
    ) -> StoreResult<Vec<(String, String)>> {
        // The VN emitters (M2) render from the records
        // themselves, not from content modules.
        match emitter {
            "renpy-vn/1" => return self.render_renpy(project_id, records, set_hash),
            "lumen-lvn/1" => return self.render_lumen_lvn(project_id, records, set_hash),
            "web-bundle/1" => return self.render_web_bundle(project_id, records, set_hash),
            "param-inject/1" => {
                let profile = param_inject_profile(records, set_hash)?;
                return Ok(vec![(
                    "param-inject.json".to_string(),
                    format!("{}\n", canonical_json(&profile)),
                )]);
            }
            "ink-json/1" => return self.render_ink_json(project_id, records),
            "style-canon-clip/1" => return self.render_style_canon_clip(records),
            "faceparams-clip/1" => return self.render_faceparams_clip(records),
            _ => {}
        }
        let mut modules: Vec<(String, String, String)> = records
            .iter()
            .map(|(_, record)| content_module(emitter, set_hash, record))
            .collect();
        modules.sort();
        match emitter {
            "bevy-rust-content/1" => {
                let mut files: Vec<(String, String)> = modules
                    .iter()
                    .map(|(module, _, body)| (format!("{module}.rs"), body.clone()))
                    .collect();
                let mut lib = format!(
                    "//! Generated by meister_emit (emitter bevy-rust-content/1). Do not edit by hand.
//! Subject set: {set_hash}

"
                );
                for (module, _, _) in &modules {
                    lib.push_str(&format!("pub mod {module};\n"));
                }
                files.push(("lib.rs".to_string(), lib));
                Ok(files)
            }
            "bevy-shell/1" => {
                let package = project_id.replace('-', "_");
                let mut files: Vec<(String, String)> = Vec::new();
                files.push((
                    "Cargo.toml".to_string(),
                    format!(
                        "# Generated by meister_emit (emitter bevy-shell/1).
[package]
name = \"{package}\"
version = \"0.1.0\"
edition = \"2024\"

[dependencies]
# The estate engine line is Bevy 0.20 (the Niflheim
# build pins it); the shell's content modules are
# engine-neutral data and compile without it.
"
                    ),
                ));
                files.push((
                    "rust-toolchain.toml".to_string(),
                    "# The estate nightly pin (the meister repo's own rust-toolchain.toml).
[toolchain]
channel = \"nightly-2026-10-30\"
"
                    .to_string(),
                ));
                let mut mod_rs = String::new();
                for (module, _, _) in &modules {
                    mod_rs.push_str(&format!("pub mod {module};\n"));
                }
                mod_rs.push_str(&format!(
                    "\npub const RECORD_COUNT: usize = {};\n",
                    modules.len()
                ));
                files.push(("src/content/mod.rs".to_string(), mod_rs));
                for (module, _, body) in &modules {
                    files.push((format!("src/content/{module}.rs"), body.clone()));
                }
                files.push((
                    "src/main.rs".to_string(),
                    format!(
                        "//! Generated shell for {project_id} (emitter bevy-shell/1).\n\n#[allow(dead_code)]\nmod content;\n\nfn main() {{\n    println!(\"{project_id}: {{}} frozen content records\", content::RECORD_COUNT);\n}}\n"
                    ),
                ));
                Ok(files)
            }
            _ => Err(StoreError::new(
                "emitter_unknown",
                format!("no emitter named {emitter} in this build"),
            )),
        }
    }

    /// The frozen dialogue subjects of an emission, sorted by
    /// dialogue id; any other record kind refuses by name.
    pub(super) fn dialogue_subjects<'a>(
        records: &'a [(String, Value)],
        emitter: &str,
    ) -> StoreResult<Vec<&'a Value>> {
        let mut dialogues: Vec<&Value> = Vec::with_capacity(records.len());
        for (_, record) in records {
            if record["record_type"].as_str() != Some("meister_dialogue") {
                return Err(StoreError::new(
                    "subject_kind",
                    format!(
                        "emitter {emitter} takes dialogue records only; subject {} is {}",
                        record["envelope"]["record_id"].as_str().unwrap_or("?"),
                        record["record_type"].as_str().unwrap_or("?"),
                    ),
                ));
            }
            dialogues.push(record);
        }
        dialogues.sort_by(|a, b| {
            a["dialogue_id"]
                .as_str()
                .unwrap_or("")
                .cmp(b["dialogue_id"].as_str().unwrap_or(""))
        });
        Ok(dialogues)
    }

    /// Flag declarations (`id` -> the declaration object) from
    /// the project's `flags` systems.
    pub(super) fn flag_declarations(
        &self,
        project_id: &str,
    ) -> StoreResult<BTreeMap<String, Value>> {
        let mut out = BTreeMap::new();
        for (_, record) in self.read_system_records(project_id)? {
            if record["kind"].as_str() != Some("flags") {
                continue;
            }
            if let Some(list) = record["spec"]["flags"].as_array() {
                for flag in list {
                    if let Some(id) = flag["id"].as_str() {
                        out.insert(id.to_string(), flag.clone());
                    }
                }
            }
        }
        Ok(out)
    }

    /// Every flag a set of dialogues names in conditions or
    /// effects, sorted.
    pub(super) fn used_flags(dialogues: &[&Value]) -> BTreeSet<String> {
        let mut used = BTreeSet::new();
        for dialogue in dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    for key in ["conditions", "effects"] {
                        if let Some(list) = line[key].as_array() {
                            for entry in list {
                                if let Some(flag) = entry["flag"].as_str() {
                                    used.insert(flag.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        used
    }

    /// Emitter `ink-json/1` (VN-2): the subjects as one
    /// interchange document at `story.ink.json`.
    pub(super) fn render_ink_json(
        &self,
        project_id: &str,
        records: &[(String, Value)],
    ) -> StoreResult<Vec<(String, String)>> {
        let dialogues = Self::dialogue_subjects(records, "ink-json/1")?;
        let declarations = self.flag_declarations(project_id)?;
        let mut variables = serde_json::Map::new();
        for flag in Self::used_flags(&dialogues) {
            let declaration = declarations.get(&flag).ok_or_else(|| {
                StoreError::new(
                    "flag_undeclared",
                    format!("flag {flag} is not declared in this project"),
                )
            })?;
            variables.insert(
                flag,
                json!({
                    "type": declaration["type"].as_str().unwrap_or("bool"),
                    "initial": declaration.get("initial").cloned().unwrap_or(json!(false)),
                }),
            );
        }
        let doc = crate::ink::dialogues_to_ink_json(&dialogues, &Value::Object(variables))
            .map_err(|e| StoreError::new(e.code, e.message))?;
        Ok(vec![(
            "story.ink.json".to_string(),
            format!("{}\n", canonical_json(&doc)),
        )])
    }

    /// The `style-canon-clip/1` emitter (M1): each subject must
    /// be a frozen `style_canon` system record; its spec — the
    /// canon document, validated at define time under the SC1
    /// loader law — is compiled to a `torogao-motion-clip/2`
    /// document by `crate::style_canon`. One file per canon,
    /// named for its `canon_id`, ordered by `canon_id`. The
    /// clip's freeze date is the canon's own freeze date, so an
    /// emission is a pure function of the frozen records. Any
    /// other subject kind refuses by name (`subject_kind`), and
    /// a canon whose channels carry no performance term refuses
    /// with its SC1 code at compile time.
    pub(super) fn render_style_canon_clip(
        &self,
        records: &[(String, Value)],
    ) -> StoreResult<Vec<(String, String)>> {
        let mut canons: Vec<&Value> = Vec::with_capacity(records.len());
        for (_, record) in records {
            if record["record_type"].as_str() != Some("meister_system")
                || record["kind"].as_str() != Some(crate::style_canon::SYSTEM_KIND)
            {
                return Err(StoreError::new(
                    "subject_kind",
                    format!(
                        "emitter {} takes style_canon system records only; subject {} is {}",
                        crate::style_canon::EMITTER,
                        record["envelope"]["record_id"].as_str().unwrap_or("?"),
                        record["record_type"].as_str().unwrap_or("?"),
                    ),
                ));
            }
            canons.push(&record["spec"]);
        }
        canons.sort_by(|a, b| {
            a["canon_id"]
                .as_str()
                .unwrap_or("")
                .cmp(b["canon_id"].as_str().unwrap_or(""))
        });
        let mut files = Vec::with_capacity(canons.len());
        for canon in canons {
            let date = canon["freeze"]["date"].as_str().unwrap_or("");
            let clip = crate::style_canon::compile_canon(canon, date)
                .map_err(|e| StoreError::new(e.code, e.message))?;
            files.push((
                format!(
                    "{}.clip.json",
                    canon["canon_id"].as_str().unwrap_or("canon")
                ),
                format!("{}\n", canonical_json(&clip)),
            ));
        }
        Ok(files)
    }


    /// The `faceparams-clip/1` emitter (VTuber grill item 3,
    /// 2026-12-28): each subject must be a frozen
    /// `faceparams_take` system record; its spec's take —
    /// an estate-faceparams/1 extended take, validated at
    /// define time by `crate::faceparams` — is compiled to a
    /// `torogao-motion-clip/2` document. Gesture events ride a
    /// `<system_id>.gestures.json` sidecar beside the clip
    /// (motion-clip/2 has no event form; they are never faked
    /// into a channel). One clip per take, ordered by
    /// system_id. Any other subject kind refuses by name
    /// (`subject_kind`).
    pub(super) fn render_faceparams_clip(
        &self,
        records: &[(String, Value)],
    ) -> StoreResult<Vec<(String, String)>> {
        let mut subjects: Vec<&Value> = Vec::with_capacity(records.len());
        for (_, record) in records {
            if record["record_type"].as_str() != Some("meister_system")
                || record["kind"].as_str() != Some(crate::faceparams::SYSTEM_KIND)
            {
                return Err(StoreError::new(
                    "subject_kind",
                    format!(
                        "emitter {} takes faceparams_take system records only; subject {} is {}",
                        crate::faceparams::EMITTER,
                        record["envelope"]["record_id"].as_str().unwrap_or("?"),
                        record["kind"].as_str().unwrap_or("?"),
                    ),
                ));
            }
            subjects.push(record);
        }
        subjects.sort_by(|a, b| {
            a["system_id"]
                .as_str()
                .unwrap_or("")
                .cmp(b["system_id"].as_str().unwrap_or(""))
        });
        let mut files = Vec::new();
        for record in subjects {
            let system_id = record["system_id"].as_str().unwrap_or("take");
            let take = crate::faceparams::parse_take(record["spec"]["take"].as_str().unwrap_or(""))
                .map_err(|e| StoreError::new(e.code, e.message))?;
            let compiled = crate::faceparams::compile_take(&take, system_id);
            files.push((
                format!("{system_id}.clip.json"),
                format!("{}\n", canonical_json(&compiled.clip)),
            ));
            if let Some(sidecar) = &compiled.gestures {
                files.push((
                    format!("{system_id}.gestures.json"),
                    format!("{}\n", canonical_json(sidecar)),
                ));
            }
        }
        Ok(files)
    }

    /// Emitter `renpy-vn/1` (M2): the subjects as a runnable
    /// Ren'Py project — `game/script.rpy` (one label per line,
    /// explicit jumps, menus for choices, `default`s for story
    /// flags), `game/characters.rpy`, `game/options.rpy`.
    /// Dialogues play in dialogue-id order; a dialogue's last
    /// line jumps to the next dialogue, and the last dialogue
    /// jumps to `meister_end`, which returns.
    pub(super) fn render_renpy(
        &self,
        project_id: &str,
        records: &[(String, Value)],
        set_hash: &str,
    ) -> StoreResult<Vec<(String, String)>> {
        let dialogues = Self::dialogue_subjects(records, "renpy-vn/1")?;
        let project = self.read_project(project_id)?;
        let project_name = project["name"].as_str().unwrap_or(project_id);
        let declarations = self.flag_declarations(project_id)?;

        // Python-side names for flags, with collisions refused.
        let mut flag_py: BTreeMap<String, String> = BTreeMap::new();
        for flag in Self::used_flags(&dialogues) {
            if !declarations.contains_key(&flag) {
                return Err(StoreError::new(
                    "flag_undeclared",
                    format!("flag {flag} is not declared in this project"),
                ));
            }
            let py = rpy_ident(&flag);
            if flag_py.values().any(|v| v == &py) {
                return Err(StoreError::new(
                    "flag_name_collision",
                    format!("flag {flag} maps to Python name {py}, already taken"),
                ));
            }
            flag_py.insert(flag, py);
        }

        // Characters: every speaker, display name from canon.
        let mut display_names: BTreeMap<String, String> = BTreeMap::new();
        for record in self.read_cast_records(project_id)? {
            if let Some(id) = record["character_id"].as_str() {
                let display = record["identity"]["display_name"]
                    .as_str()
                    .unwrap_or(id)
                    .to_string();
                display_names.insert(id.to_string(), display);
            }
        }
        let mut speakers: BTreeSet<String> = BTreeSet::new();
        for dialogue in &dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    if let Some(speaker) = line["speaker"].as_str() {
                        speakers.insert(speaker.to_string());
                    }
                }
            }
        }
        let mut speaker_py: BTreeMap<String, String> = BTreeMap::new();
        for speaker in &speakers {
            let py = rpy_ident(speaker);
            if speaker_py.values().any(|v| v == &py) {
                return Err(StoreError::new(
                    "speaker_name_collision",
                    format!("speaker {speaker} maps to Python name {py}, already taken"),
                ));
            }
            speaker_py.insert(speaker.clone(), py);
        }

        // Labels: one per line, collisions refused.
        let label_of = |dialogue: &Value, line: &Value| -> String {
            format!(
                "{}_{}",
                rpy_ident(dialogue["dialogue_id"].as_str().unwrap_or("")),
                rpy_ident(line["id"].as_str().unwrap_or(""))
            )
        };
        let mut labels: BTreeSet<String> = BTreeSet::new();
        for dialogue in &dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    let label = label_of(dialogue, line);
                    if !labels.insert(label.clone()) {
                        return Err(StoreError::new(
                            "label_collision",
                            format!("two lines map to Ren'Py label {label}"),
                        ));
                    }
                }
            }
        }
        let first_label = dialogues
            .first()
            .and_then(|d| d["lines"].as_array())
            .and_then(|lines| lines.first())
            .map(|line| label_of(dialogues[0], line))
            .ok_or_else(|| {
                StoreError::new("subject_empty", "the subjects hold no lines to emit")
            })?;

        let mut characters = format!(
            "# Generated by meister_emit (emitter renpy-vn/1). Do not edit by hand.\n# Subject set: {set_hash}\n\n"
        );
        for speaker in &speakers {
            let display = display_names
                .get(speaker)
                .map(String::as_str)
                .unwrap_or(speaker.as_str());
            characters.push_str(&format!(
                "define {} = Character(\"{}\")\n",
                speaker_py[speaker],
                rpy_escape_string(display)
            ));
        }

        let options = format!(
            "# Generated by meister_emit (emitter renpy-vn/1). Do not edit by hand.\n# Subject set: {set_hash}\n\ndefine config.name = \"{}\"\ndefine config.version = \"0.1.0\"\n\ndefine build.name = \"{}\"\n",
            rpy_escape_string(project_name),
            rpy_ident(project_id),
        );

        let mut script = format!(
            "# Generated by meister_emit (emitter renpy-vn/1). Do not edit by hand.\n# Subject set: {set_hash}\n\n"
        );
        for (flag, py) in &flag_py {
            let declaration = &declarations[flag];
            let initial = declaration.get("initial").cloned().unwrap_or(json!(false));
            script.push_str(&format!("default {py} = {}\n", rpy_literal(&initial)));
        }
        if !flag_py.is_empty() {
            script.push('\n');
        }
        script.push_str(&format!("label start:\n    jump {first_label}\n"));
        for (di, dialogue) in dialogues.iter().enumerate() {
            let lines = dialogue["lines"].as_array().cloned().unwrap_or_default();
            for (li, line) in lines.iter().enumerate() {
                let label = label_of(dialogue, line);
                let next = if li + 1 < lines.len() {
                    label_of(dialogue, &lines[li + 1])
                } else if di + 1 < dialogues.len() {
                    let next_dialogue = dialogues[di + 1];
                    next_dialogue["lines"]
                        .as_array()
                        .and_then(|ls| ls.first())
                        .map(|l| label_of(next_dialogue, l))
                        .unwrap_or_else(|| "meister_end".to_string())
                } else {
                    "meister_end".to_string()
                };
                script.push_str(&format!("\nlabel {label}:\n"));
                script.push_str(&render_renpy_line(
                    line,
                    &next,
                    dialogue,
                    &label_of,
                    &speaker_py,
                    &flag_py,
                ));
            }
        }
        script.push_str("\nlabel meister_end:\n    return\n");

        Ok(vec![
            ("game/characters.rpy".to_string(), characters),
            ("game/options.rpy".to_string(), options),
            ("game/script.rpy".to_string(), script),
        ])
    }

    /// Emitter `lumen-lvn/1` (G-L3): the subjects as one LVN
    /// project file, `story.lvn` — the meister -> lumen route.
    /// Canon goes in as dialogue records; LVN source comes out;
    /// lumen-lvn's own compiler freezes it (LVN SPEC LQ-8:
    /// canon is meister's structured story data, LVN is the
    /// host-side authoring surface). Dialogues play in
    /// dialogue-id order; a dialogue's last line jumps to the
    /// next dialogue with lines, and the last jumps to
    /// `meister_end`, which ends the story. Each dialogue's
    /// first block carries a save-anchor heading.
    pub(super) fn render_lumen_lvn(
        &self,
        project_id: &str,
        records: &[(String, Value)],
        set_hash: &str,
    ) -> StoreResult<Vec<(String, String)>> {
        let dialogues = Self::dialogue_subjects(records, "lumen-lvn/1")?;
        let project = self.read_project(project_id)?;
        let project_name = project["name"].as_str().unwrap_or(project_id);
        let declarations = self.flag_declarations(project_id)?;

        // Flag variables: LVN name per flag, collisions
        // refused. Every used flag is declared `shared`:
        // line conditions are flow conditions, which LVN
        // allows over shared variables only.
        let mut flag_lvn: BTreeMap<String, String> = BTreeMap::new();
        for flag in Self::used_flags(&dialogues) {
            if !declarations.contains_key(&flag) {
                return Err(StoreError::new(
                    "flag_undeclared",
                    format!("flag {flag} is not declared in this project"),
                ));
            }
            let name = rpy_ident(&flag);
            if flag_lvn.values().any(|v| v == &name) {
                return Err(StoreError::new(
                    "flag_name_collision",
                    format!("flag {flag} maps to LVN name {name}, already taken"),
                ));
            }
            flag_lvn.insert(flag, name);
        }

        // Actors: every non-empty speaker, collisions refused.
        let mut speakers: BTreeSet<String> = BTreeSet::new();
        for dialogue in &dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    if let Some(speaker) = line["speaker"].as_str()
                        && !speaker.is_empty()
                    {
                        speakers.insert(speaker.to_string());
                    }
                }
            }
        }
        let mut speaker_lvn: BTreeMap<String, String> = BTreeMap::new();
        for speaker in &speakers {
            let name = rpy_ident(speaker);
            if speaker_lvn.values().any(|v| v == &name) {
                return Err(StoreError::new(
                    "speaker_name_collision",
                    format!("speaker {speaker} maps to LVN name {name}, already taken"),
                ));
            }
            speaker_lvn.insert(speaker.clone(), name);
        }

        // Labels: one per line, collisions refused.
        let label_of = |dialogue: &Value, line: &Value| -> String {
            format!(
                "{}_{}",
                rpy_ident(dialogue["dialogue_id"].as_str().unwrap_or("")),
                rpy_ident(line["id"].as_str().unwrap_or(""))
            )
        };
        let mut labels: BTreeSet<String> = BTreeSet::new();
        for dialogue in &dialogues {
            if let Some(lines) = dialogue["lines"].as_array() {
                for line in lines {
                    let label = label_of(dialogue, line);
                    if !labels.insert(label.clone()) {
                        return Err(StoreError::new(
                            "label_collision",
                            format!("two lines map to LVN label {label}"),
                        ));
                    }
                }
            }
        }
        if !dialogues
            .iter()
            .any(|d| d["lines"].as_array().is_some_and(|lines| !lines.is_empty()))
        {
            return Err(StoreError::new(
                "subject_empty",
                "the subjects hold no lines to emit",
            ));
        }

        let mut story = format!(
            "# Generated by meister_emit (emitter lumen-lvn/1). Do not edit by hand.\n\
             # Subject set: {set_hash}\n\n\
             @format lvn-script/1\n\
             @title \"{}\"\n",
            lvn_escape_string(project_name)
        );

        if !flag_lvn.is_empty() {
            story.push_str("\n@state\n");
            for (flag, name) in &flag_lvn {
                let declaration = &declarations[flag];
                let initial = declaration.get("initial").cloned().unwrap_or(json!(false));
                let ty = match declaration["type"].as_str() {
                    Some(t @ ("bool" | "int" | "float" | "string")) => t.to_string(),
                    _ => match &initial {
                        Value::Bool(_) => "bool".to_string(),
                        Value::Number(n) if n.is_f64() => "float".to_string(),
                        Value::Number(_) => "int".to_string(),
                        Value::String(_) => "string".to_string(),
                        other => {
                            return Err(StoreError::new(
                                "flag_type_unsupported",
                                format!("flag {flag} initial {other} has no LVN type"),
                            ));
                        }
                    },
                };
                let literal = lvn_literal(&initial)?;
                story.push_str(&format!("    f.{name}: {ty} = {literal} shared\n"));
            }
        }

        for name in speaker_lvn.values() {
            story.push_str(&format!("\n@actor {name}\n    expressions: neutral\n"));
        }

        for (di, dialogue) in dialogues.iter().enumerate() {
            let lines = dialogue["lines"].as_array().cloned().unwrap_or_default();
            for (li, line) in lines.iter().enumerate() {
                let label = label_of(dialogue, line);
                let next = if li + 1 < lines.len() {
                    label_of(dialogue, &lines[li + 1])
                } else {
                    dialogues[di + 1..]
                        .iter()
                        .find_map(|d| {
                            d["lines"]
                                .as_array()
                                .and_then(|ls| ls.first())
                                .map(|l| label_of(d, l))
                        })
                        .unwrap_or_else(|| "meister_end".to_string())
                };
                story.push('\n');
                if li == 0 {
                    story.push_str(&format!(
                        "* {label} | \"{}\"\n",
                        lvn_escape_string(dialogue["dialogue_id"].as_str().unwrap_or(""),)
                    ));
                } else {
                    story.push_str(&format!("* {label}\n"));
                }
                story.push_str(&render_lvn_line(
                    line,
                    &next,
                    dialogue,
                    &label_of,
                    &speaker_lvn,
                    &flag_lvn,
                )?);
            }
        }
        story.push_str("\n* meister_end\n    end\n");

        Ok(vec![("story.lvn".to_string(), story)])
    }

    /// Emitter `web-bundle/1` (web kit fold, 2026-12-27):
    /// the subjects as a web-runtime game project --
    /// `game.js` (the fixed VN presenter of
    /// `store::emit::WEB_VN_PRESENTER` with the canon
    /// embedded as data) + `level.json` (the packager's
    /// stage spec) -- which the engines' `web build` verbs
    /// package into an estate-web-bundle/1 bundle. Canon
    /// values travel verbatim under their own ids (no
    /// renaming, so no name-collision class exists); the
    /// refusals are the shapes with no web form:
    /// `subject_kind` / `subject_empty` (via
    /// dialogue_subjects and the lines check),
    /// `flag_undeclared`, `label_collision` (two lines of
    /// one dialogue sharing an id -- the presenter's
    /// address space), and `choice_target_missing` (a
    /// choice whose target is not a line of its own
    /// dialogue; the presenter plays within one dialogue
    /// at a time). The stage spec carries one marker orb
    /// because the packager's level contract requires a
    /// non-empty orbs array; the presenter does not collect
    /// orbs. `heroNode` is the runtime export form's
    /// measured root name; the packager re-validates it
    /// against the real GLB at package time.
    pub(super) fn render_web_bundle(
        &self,
        project_id: &str,
        records: &[(String, Value)],
        set_hash: &str,
    ) -> StoreResult<Vec<(String, String)>> {
        let dialogues = Self::dialogue_subjects(records, "web-bundle/1")?;
        let project = self.read_project(project_id)?;
        let project_name = project["name"].as_str().unwrap_or(project_id);
        let declarations = self.flag_declarations(project_id)?;

        // Flags: initial values from the declarations,
        // under the canon ids themselves.
        let mut flags = serde_json::Map::new();
        for flag in Self::used_flags(&dialogues) {
            let declaration = declarations.get(&flag).ok_or_else(|| {
                StoreError::new(
                    "flag_undeclared",
                    format!("flag {flag} is not declared in this project"),
                )
            })?;
            flags.insert(
                flag,
                declaration.get("initial").cloned().unwrap_or(json!(false)),
            );
        }

        // Dialogues: well-shaped entries verbatim; line ids
        // unique per dialogue; choice targets resolve
        // inside their own dialogue.
        let mut out_dialogues = Vec::new();
        let mut any_lines = false;
        for dialogue in &dialogues {
            let lines = dialogue["lines"].as_array().cloned().unwrap_or_default();
            let ids: BTreeSet<&str> = lines.iter().filter_map(|l| l["id"].as_str()).collect();
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            let mut out_lines = Vec::new();
            for line in &lines {
                let (Some(id), Some(speaker), Some(text)) = (
                    line["id"].as_str(),
                    line["speaker"].as_str(),
                    line["text"].as_str(),
                ) else {
                    continue;
                };
                if !seen.insert(id) {
                    return Err(StoreError::new(
                        "label_collision",
                        format!(
                            "dialogue {} holds two lines named {id}",
                            dialogue["dialogue_id"].as_str().unwrap_or("?")
                        ),
                    ));
                }
                any_lines = true;
                let mut entry = serde_json::Map::new();
                entry.insert("id".into(), json!(id));
                entry.insert("speaker".into(), json!(speaker));
                entry.insert("text".into(), json!(text));
                for key in ["conditions", "effects"] {
                    if let Some(list) = line[key].as_array()
                        && !list.is_empty()
                    {
                        entry.insert(key.into(), Value::Array(list.clone()));
                    }
                }
                if let Some(choices) = line["choices"].as_array()
                    && !choices.is_empty()
                {
                    for choice in choices {
                        let target = choice["target"].as_str().unwrap_or("");
                        if !ids.contains(target) {
                            return Err(StoreError::new(
                                "choice_target_missing",
                                format!(
                                    "line {id} choice targets {target}, not a line of dialogue {}",
                                    dialogue["dialogue_id"].as_str().unwrap_or("?")
                                ),
                            ));
                        }
                    }
                    entry.insert("choices".into(), Value::Array(choices.clone()));
                }
                out_lines.push(Value::Object(entry));
            }
            out_dialogues.push(json!({
                "id": dialogue["dialogue_id"].as_str().unwrap_or(""),
                "lines": out_lines,
            }));
        }
        if !any_lines {
            return Err(StoreError::new(
                "subject_empty",
                "the subjects hold no lines to emit",
            ));
        }

        let story = json!({
            "title": project_name,
            "flags": Value::Object(flags),
            "dialogues": out_dialogues,
        });
        let game_js = WEB_VN_PRESENTER
            .replace("/*__SET_HASH__*/", set_hash)
            .replace("/*__STORY__*/", &canonical_json(&story));
        let level = json!({
            "title": project_name,
            "heroNode": "Root",
            "ground": {"size": 24, "color": [0.16, 0.17, 0.2, 1]},
            "orbRadius": 0.32,
            "orbs": [{"at": [8, -6], "y": 0.55, "color": [1.0, 0.75, 0.25, 1]}],
            "stepLimit": 1800,
        });
        Ok(vec![
            ("game.js".to_string(), game_js),
            (
                "level.json".to_string(),
                format!("{}\n", canonical_json(&level)),
            ),
        ])
    }
    pub(super) fn asset_file(&self, project_id: &str, asset_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("assets")
            .join(format!("{asset_id}.json"))
    }

    pub(super) fn read_asset(&self, project_id: &str, asset_id: &str) -> StoreResult<Value> {
        let raw = fs::read_to_string(self.asset_file(project_id, asset_id)).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("asset {asset_id} not found in {project_id}"),
            )
        })?;
        serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("asset record: {e}")))
    }

    pub(super) fn sprite_file(&self, project_id: &str, character_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("sprites")
            .join(format!("{character_id}.json"))
    }

    pub(super) fn read_sprite(&self, project_id: &str, character_id: &str) -> StoreResult<Value> {
        let raw = fs::read_to_string(self.sprite_file(project_id, character_id)).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("no sprite-motion registration for {character_id} in {project_id}"),
            )
        })?;
        serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("sprite record: {e}")))
    }

    /// `meister_sprite_register`: persist one DESIGN §7
    /// sprite-motion manifest entry on the project spine, under
    /// `sprites/<character_id>.json`. The entry is validated to
    /// the manifest's own rules (kind, sha256-hex hashes, at
    /// least one art or frozen-clip hash) before anything is
    /// written; the character must already be in the cast, as
    /// with asset intake. Meister is the SFW lane: an entry
    /// labelled `nsfw` is refused by name — its registry home
    /// is the torogao side, never this store. Re-registering
    /// the identical entry is idempotent; a changed entry for
    /// the same character is a conflict, never an overwrite
    /// (the identity-lock precedent). The record is born
    /// `candidate` and is covered by the project state hash
    /// from the moment it lands.
    pub fn sprite_register(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_sprite_register(args))
    }

    pub(super) fn plan_sprite_register(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let manifest = args
            .get("manifest")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("manifest must be an object"))?;
        let kind = manifest["kind"].as_str().unwrap_or("");
        if kind != "sprite-motion" && kind != "sprite-set" {
            return Err(StoreError::invalid_record(format!(
                "manifest kind is {kind:?}, not \"sprite-motion\" or \"sprite-set\""
            )));
        }
        let character_id = valid_id(manifest["character_id"].as_str().ok_or_else(|| {
            StoreError::invalid_record("manifest character_id must be a string")
        })?)?;
        if self.find_cast(&project_id, &character_id).is_none() {
            return Err(StoreError::new(
                "character_unknown",
                format!(
                    "sprite registration names character {character_id}, who is not in {project_id}"
                ),
            ));
        }
        let label = manifest["content_label"].as_str().unwrap_or("");
        if label == "nsfw" {
            return Err(StoreError::new(
                "lane_mismatch",
                "sprite-motion entry is labelled nsfw; its registry home is the torogao side, never the meister store".to_string(),
            ));
        }
        if label != "sfw" {
            return Err(StoreError::invalid_record(format!(
                "manifest content_label is {label:?}, not \"sfw\""
            )));
        }
        let check_hash = |what: &str, h: &Value| -> StoreResult<String> {
            let h = h.as_str().ok_or_else(|| {
                StoreError::invalid_record(format!("{what} holds a non-string hash"))
            })?;
            if h.len() != 64
                || !h
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err(StoreError::invalid_record(format!(
                    "{what} hash is not a sha256 hex digest: {h:?}"
                )));
            }
            Ok(h.to_string())
        };
        if kind == "sprite-set" {
            Self::validate_sprite_set_actions(manifest)?;
        } else {
        check_hash("rig_hash", &manifest["rig_hash"])?;
        let check_hashes = |key: &str| -> StoreResult<Vec<String>> {
            let arr = manifest[key].as_array().ok_or_else(|| {
                StoreError::invalid_record(format!("manifest {key} is missing or not an array"))
            })?;
            if arr.len() > MAX_CHAIN_ENTRIES {
                return Err(StoreError::invalid_record(format!(
                    "manifest {key} exceeds the {MAX_CHAIN_ENTRIES}-entry bound"
                )));
            }
            arr.iter().map(|h| check_hash(key, h)).collect()
        };
        let art_hashes = check_hashes("art_hashes")?;
        let frozen_clip_hashes = check_hashes("frozen_clip_hashes")?;
        if art_hashes.is_empty() && frozen_clip_hashes.is_empty() {
            return Err(StoreError::invalid_record(
                "manifest registers no art and no frozen clips".to_string(),
            ));
        }
        }
        if !manifest["provenance"].is_string() {
            return Err(StoreError::invalid_record(
                "manifest provenance is missing or not a string".to_string(),
            ));
        }
        let file = self.sprite_file(&project_id, &character_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            let existing = self.read_sprite(&project_id, &character_id)?;
            if existing["manifest"] == *manifest {
                return Ok(Planned {
                    write: None,
                    body: sprite_body(&project_id, &character_id, &file),
                });
            }
            return Err(StoreError::new(
                "conflict",
                format!(
                    "character {character_id} already carries a different sprite-motion registration in {project_id}; a changed registration needs a new ruling, not an overwrite"
                ),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": if kind == "sprite-set" { "meister_sprite_set" } else { "meister_sprite_motion" },
            "schema_version": 1,
            "project_id": project_id,
            "character_id": character_id,
            "status": "candidate",
            "envelope": envelope,
            "manifest": manifest.clone(),
        });
        let body = sprite_body(&project_id, &character_id, &file);
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_sprite_get`: read one character's sprite-motion
    /// registration back from the spine — the manifest exactly
    /// as registered, with its record status and path.
    pub fn sprite_get(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let character_id = arg_id(args, "character_id")?;
        self.read_project(&project_id)?;
        let record = self.read_sprite(&project_id, &character_id)?;
        let file = self.sprite_file(&project_id, &character_id);
        Ok(json!({
            "project_id": project_id,
            "character_id": character_id,
            "status": record["status"].as_str().unwrap_or(""),
            "manifest": record["manifest"].clone(),
            "record_path": file.display().to_string(),
        }))
    }


    /// Validate the per-action entries of a `sprite-set`
    /// manifest (sprite-forge M20): each action carries the
    /// single-manifest fields (rig hash, art hashes, frozen-clip
    /// hashes, provenance) plus a production status of
    /// candidate, accepted, or retake. The same hash discipline
    /// as the single-manifest path applies, per action.
    pub(super) fn validate_sprite_set_actions(manifest: &Value) -> StoreResult<()> {
        let check_hash = |what: &str, h: &Value| -> StoreResult<()> {
            let h = h.as_str().ok_or_else(|| {
                StoreError::invalid_record(format!("{what} holds a non-string hash"))
            })?;
            if h.len() != 64
                || !h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err(StoreError::invalid_record(format!(
                    "{what} hash is not a sha256 hex digest: {h:?}"
                )));
            }
            Ok(())
        };
        let actions = manifest["actions"].as_array().ok_or_else(|| {
            StoreError::invalid_record("sprite-set manifest actions is missing or not an array")
        })?;
        if actions.is_empty() || actions.len() > MAX_CHAIN_ENTRIES {
            return Err(StoreError::invalid_record(format!(
                "sprite-set carries {} actions, outside 1..={MAX_CHAIN_ENTRIES}",
                actions.len()
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for action in actions {
            let action_id = valid_id(action["action_id"].as_str().ok_or_else(|| {
                StoreError::invalid_record("sprite-set action action_id must be a string")
            })?)?;
            if !seen.insert(action_id.clone()) {
                return Err(StoreError::invalid_record(format!(
                    "sprite-set action {action_id} appears twice"
                )));
            }
            let status = action["status"].as_str().unwrap_or("");
            if !matches!(status, "candidate" | "accepted" | "retake") {
                return Err(StoreError::invalid_record(format!(
                    "sprite-set action {action_id} status is {status:?}, not candidate, accepted, or retake"
                )));
            }
            check_hash("rig_hash", &action["rig_hash"])?;
            let mut any_art = false;
            for key in ["art_hashes", "frozen_clip_hashes"] {
                let arr = action[key].as_array().ok_or_else(|| {
                    StoreError::invalid_record(format!(
                        "sprite-set action {action_id} {key} is missing or not an array"
                    ))
                })?;
                if arr.len() > MAX_CHAIN_ENTRIES {
                    return Err(StoreError::invalid_record(format!(
                        "sprite-set action {action_id} {key} exceeds the {MAX_CHAIN_ENTRIES}-entry bound"
                    )));
                }
                for h in arr {
                    check_hash(key, h)?;
                }
                any_art |= !arr.is_empty();
            }
            if !any_art {
                return Err(StoreError::invalid_record(format!(
                    "sprite-set action {action_id} registers no art and no frozen clips"
                )));
            }
            if !action["provenance"].is_string() {
                return Err(StoreError::invalid_record(format!(
                    "sprite-set action {action_id} provenance is missing or not a string"
                )));
            }
        }
        Ok(())
    }

    pub(super) fn map_file(&self, project_id: &str, map_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("maps")
            .join(format!("{map_id}.json"))
    }

    pub(super) fn read_map(&self, project_id: &str, map_id: &str) -> StoreResult<Value> {
        let raw = fs::read_to_string(self.map_file(project_id, map_id)).map_err(|_| {
            StoreError::new(
                "not_found",
                format!("no map bundle registered as {map_id} in {project_id}"),
            )
        })?;
        serde_json::from_str(&raw)
            .map_err(|e| StoreError::invalid_record(format!("map record: {e}")))
    }

    /// `meister_map_register`: persist one validated map bundle
    /// (sprite-forge M23) on the project spine, under
    /// `maps/<map_id>.json`. The bundle is validated in full
    /// before anything is written: structure, navigation
    /// reachability (every portal and spawn reachable from the
    /// first spawn), chunk stitching, parallax order, and —
    /// when the caller declares controller physics — the
    /// side-scroll layout grammar. A bundle that fails any
    /// validator is refused with the failures named.
    /// Re-registering the identical bundle is idempotent; a
    /// changed bundle under the same id is a conflict, never an
    /// overwrite, exactly as sprite registration.
    pub fn map_register(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_map_register(args))
    }

    pub(super) fn plan_map_register(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let raw_bundle = args
            .get("bundle")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("bundle must be an object"))?;
        let bundle: crate::map::MapBundle = serde_json::from_value(raw_bundle.clone())
            .map_err(|e| StoreError::invalid_record(format!("bundle does not parse: {e}")))?;
        let map_id = valid_id(&bundle.id)?;
        let structural = crate::map::validate_bundle(&bundle);
        if !structural.ok {
            return Err(StoreError::invalid_record(format!(
                "map bundle fails validation: {}",
                structural.errors.join("; ")
            )));
        }
        if !bundle.spawns.is_empty() {
            let nav = crate::map::nav_check(&bundle)
                .map_err(StoreError::invalid_record)?;
            if !nav.unreachable.is_empty() || !nav.blocked_points.is_empty() {
                return Err(StoreError::invalid_record(format!(
                    "map bundle has unreachable points {:?} and blocked points {:?}",
                    nav.unreachable, nav.blocked_points
                )));
            }
        }
        let chunks = crate::map::validate_chunks(&bundle);
        if !chunks.ok {
            return Err(StoreError::invalid_record(format!(
                "map bundle fails chunk validation: {}",
                chunks.errors.join("; ")
            )));
        }
        let parallax = crate::map::validate_parallax(&bundle);
        if !parallax.ok {
            return Err(StoreError::invalid_record(format!(
                "map bundle fails parallax validation: {}",
                parallax.errors.join("; ")
            )));
        }
        if let Some(raw_physics) = args.get("physics").filter(|v| v.is_object()) {
            let physics: crate::map::Physics = serde_json::from_value(raw_physics.clone())
                .map_err(|e| StoreError::invalid_record(format!("physics does not parse: {e}")))?;
            let layout = crate::map::validate_layout(&bundle, &physics);
            if !layout.ok {
                return Err(StoreError::invalid_record(format!(
                    "map bundle fails layout validation: {}",
                    layout.errors.join("; ")
                )));
            }
        }
        let file = self.map_file(&project_id, &map_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            let existing = self.read_map(&project_id, &map_id)?;
            if existing["bundle"] == *raw_bundle {
                return Ok(Planned {
                    write: None,
                    body: map_body(&project_id, &map_id, &file),
                });
            }
            return Err(StoreError::new(
                "conflict",
                format!(
                    "map {map_id} already carries a different bundle in {project_id}; a changed bundle needs a new ruling, not an overwrite"
                ),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_map_bundle",
            "schema_version": 1,
            "project_id": project_id,
            "map_id": map_id,
            "status": "candidate",
            "envelope": envelope,
            "bundle": raw_bundle.clone(),
        });
        let body = map_body(&project_id, &map_id, &file);
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_map_get`: read one registered map bundle back
    /// from the spine, exactly as registered.
    pub fn map_get(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let map_id = arg_id(args, "map_id")?;
        self.read_project(&project_id)?;
        let record = self.read_map(&project_id, &map_id)?;
        let file = self.map_file(&project_id, &map_id);
        Ok(json!({
            "project_id": project_id,
            "map_id": map_id,
            "status": record["status"].as_str().unwrap_or(""),
            "bundle": record["bundle"].clone(),
            "record_path": file.display().to_string(),
        }))
    }

    /// The cast record for one character, if the project
    /// holds it.
    pub(super) fn find_cast(&self, project_id: &str, character_id: &str) -> Option<Value> {
        self.read_cast_records(project_id)
            .ok()?
            .into_iter()
            .find(|r| r["character_id"].as_str() == Some(character_id))
    }

    pub fn asset_intake(&self, args: &Value) -> StoreResult<Value> {
        // AST-03 custody: re-intake against an asset whose
        // chain carries a human-touched node is refused,
        // and the refusal is recorded verbatim first.
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        let file = self.asset_file(&project_id, &asset_id);
        if file.exists()
            && let Ok(existing) = self.read_asset(&project_id, &asset_id)
            && chain_has_custody_node(&existing["chain"])
        {
            self.record_custody_refusal(&project_id, &asset_id, args)?;
            return Err(StoreError::new(
                "custody_frozen",
                format!(
                    "asset {asset_id} carries a finish node a human has touched; \
                     it is custody-frozen and this proposal is refused (the refusal is on record)"
                ),
            ));
        }
        self.mutate(|| self.plan_asset_intake(args))
    }

    /// Append one custody-refusal record (AST-03): the
    /// refusal itself is evidence and is kept verbatim.
    pub(super) fn record_custody_refusal(
        &self,
        project_id: &str,
        asset_id: &str,
        args: &Value,
    ) -> StoreResult<()> {
        let seq = self
            .read_family_records(project_id, "custody")
            .map_or(0, |v| v.len())
            + 1;
        let envelope = args.get("envelope").cloned().unwrap_or(Value::Null);
        let record = json!({
            "record_type": "meister_custody_refusal",
            "schema_version": 1,
            "project_id": project_id,
            "asset_id": asset_id,
            "refusal": "custody_frozen",
            "detail": "proposal touched a custody-frozen asset; refused verbatim",
            "seq": seq,
            "envelope": envelope,
            "status": "recorded",
        });
        let file = self
            .project_dir(project_id)
            .join("custody")
            .join(format!("{asset_id}-{seq}.json"));
        self.mutate(|| {
            Ok(Planned {
                write: Some((file.clone(), record.clone())),
                body: json!({}),
            })
        })?;
        Ok(())
    }

    /// `meister_asset_intake` (AST-01): intake one media
    /// artifact — its declared hash (verified against the
    /// bytes when provenance names a source path), its
    /// kind from the media map, and its provenance,
    /// including art-tool provenance per asset. An
    /// attribution is recorded as `verified` or
    /// `unverifiable` (the default); an unverifiable one is
    /// marked, never repeated as fact. An asset of a locked
    /// character records the character's current lock hash
    /// (AST-04).
    pub(super) fn plan_asset_intake(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        let sha = req_text(args, "sha256", MAX_ID_CHARS)?.to_lowercase();
        if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(StoreError::invalid("sha256 must be 64 hex characters"));
        }
        let kind = req_text(args, "kind", MAX_ID_CHARS)?;
        if !ASSET_KINDS.contains(&kind.as_str()) {
            return Err(StoreError::invalid_record(format!(
                "kind {kind} is not in the media map"
            )));
        }
        self.read_project(&project_id)?;
        let provenance = args
            .get("provenance")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("provenance must be an object"))?
            .clone();
        let tool = provenance["tool"].as_str().unwrap_or("");
        if tool.is_empty() {
            return Err(StoreError::invalid_record(
                "provenance is missing its art tool",
            ));
        }
        let attribution = provenance["attribution"]
            .as_str()
            .unwrap_or("unverifiable")
            .to_string();
        if !["verified", "unverifiable"].contains(&attribution.as_str()) {
            return Err(StoreError::invalid_record(
                "attribution must be verified or unverifiable",
            ));
        }
        let mut provenance = provenance;
        provenance["attribution"] = json!(attribution);
        if let Some(source_path) = provenance["source_path"].as_str() {
            let bytes = fs::read(source_path).map_err(|e| {
                StoreError::io(format!("cannot read asset source {source_path}: {e}"))
            })?;
            if bytes.len() > 32 * 1024 * 1024 {
                return Err(StoreError::new(
                    "bound_exceeded",
                    "asset source exceeds the 32 MiB read bound",
                ));
            }
            let actual = sha256_hex(&bytes);
            if actual != sha {
                return Err(StoreError::new(
                    "asset_hash_mismatch",
                    format!(
                        "declared sha256 {sha} does not match the bytes at {source_path} ({actual})"
                    ),
                ));
            }
        }
        let mut character_id: Option<String> = None;
        let mut lock_hash: Option<String> = None;
        if let Some(cid) = provenance["character_id"].as_str() {
            let cast = self.find_cast(&project_id, cid).ok_or_else(|| {
                StoreError::new(
                    "character_unknown",
                    format!("asset names character {cid}, who is not in {project_id}"),
                )
            })?;
            character_id = Some(cid.to_string());
            if let Some(lock) = cast.get("identity_lock").filter(|v| !v.is_null()) {
                lock_hash = lock["lock_hash"].as_str().map(str::to_string);
            }
        }
        let file = self.asset_file(&project_id, &asset_id);
        self.refuse_if_frozen_file(&project_id, &file)?;
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("asset {asset_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_asset",
            "schema_version": 1,
            "project_id": project_id,
            "asset_id": asset_id,
            "sha256": sha,
            "kind": kind,
            "provenance": provenance,
            "character_id": character_id,
            "lock_hash": lock_hash,
            "chain": args.get("chain").cloned().unwrap_or(Value::Null),
            "drift": args.get("drift").cloned().unwrap_or(Value::Null),
            "envelope": envelope,
            "status": "candidate",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "asset_id": asset_id,
                "sha256": sha,
                "status": "candidate",
            }),
        })
    }

    /// `meister_asset_chain_get` (AST-02/03/04): judge one
    /// asset's keeper chain. A missing chain is the typed
    /// state `absent-unverified`. A present chain is
    /// checked field by field — the first missing field is
    /// named (`chain_incomplete`, the published gate: an
    /// incomplete chain is not a keeper) — then its final
    /// hash against the asset's, its claimed verdict
    /// against the standing verdict record
    /// (`canon_unadopted`), the drift measurement an
    /// admitted keeper must carry (`drift_unmeasured`),
    /// and the character lock it was taken under
    /// (`lock_stale`).
    pub fn asset_chain_get(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        self.read_project(&project_id)?;
        let asset = self.read_asset(&project_id, &asset_id)?;
        // AST-04: the lock the asset was taken under must
        // still be the character's lock.
        if let (Some(cid), Some(taken)) =
            (asset["character_id"].as_str(), asset["lock_hash"].as_str())
        {
            let current = self
                .find_cast(&project_id, cid)
                .and_then(|cast| {
                    cast.get("identity_lock")
                        .filter(|v| !v.is_null())
                        .and_then(|lock| lock["lock_hash"].as_str().map(str::to_string))
                })
                .unwrap_or_default();
            if current != taken {
                return Err(StoreError::new(
                    "lock_stale",
                    format!(
                        "asset {asset_id} was taken under lock {taken} for {cid}; the standing lock is {current}"
                    ),
                ));
            }
        }
        let state = match asset["envelope"]["record_id"].as_str() {
            Some(rid) => match self.latest_rulings(&project_id).get(rid) {
                Some(r) if r == "adopt" => "admitted",
                Some(r) if r == "quarantine" => "quarantined",
                _ => "candidate",
            },
            None => "candidate",
        };
        let chain = &asset["chain"];
        if chain.is_null() {
            return Ok(json!({
                "project_id": project_id,
                "asset_id": asset_id,
                "chain_complete": false,
                "chain_state": "absent-unverified",
                "state": state,
                "chain": Value::Null,
            }));
        }
        for field in CHAIN_FIELDS {
            if !chain_field_present(chain, field) {
                return Err(StoreError::new(
                    "chain_incomplete",
                    format!("asset {asset_id}: keeper chain is missing {field}"),
                ));
            }
        }
        if chain["final_sha256"].as_str() != asset["sha256"].as_str() {
            return Err(StoreError::new(
                "chain_hash_mismatch",
                format!(
                    "asset {asset_id}: chain final hash {} != asset hash {}",
                    chain["final_sha256"], asset["sha256"]
                ),
            ));
        }
        if chain["verdict"]["ruling"].as_str() == Some("admitted") && state != "admitted" {
            return Err(StoreError::new(
                "canon_unadopted",
                format!(
                    "asset {asset_id}: the chain claims admission but no verdict record adopts it"
                ),
            ));
        }
        if state == "admitted" && asset["drift"].is_null() {
            return Err(StoreError::new(
                "drift_unmeasured",
                format!("asset {asset_id} stands admitted with no drift measurement attached"),
            ));
        }
        Ok(json!({
            "project_id": project_id,
            "asset_id": asset_id,
            "chain_complete": true,
            "chain_state": "complete",
            "state": state,
            "chain": chain,
        }))
    }

    pub fn asset_route(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_asset_route(args))
    }

    /// `meister_asset_route` (AST-05): record a handoff of
    /// one asset to its owning specialist — lumen (media),
    /// eigenstyle (voice style), bloch (lessons), fathom
    /// (clean-room study). Meister records the handoff and
    /// re-implements nothing. A missing asset record is
    /// `record_missing`; a stale lock refuses (AST-04);
    /// fathom is spec-only — a route claiming the asset
    /// itself for fathom is `fathom_asset_refused`.
    pub(super) fn plan_asset_route(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let asset_id = arg_id(args, "asset_id")?;
        let target = req_text(args, "target", MAX_ID_CHARS)?;
        if !["lumen", "eigenstyle", "bloch", "fathom"].contains(&target.as_str()) {
            return Err(StoreError::invalid(format!(
                "target must be lumen, eigenstyle, bloch or fathom, not {target}"
            )));
        }
        let purpose = req_text(args, "purpose", MAX_TEXT_CHARS)?;
        let mode = args.get("mode").and_then(Value::as_str).unwrap_or("spec");
        if !["spec", "asset"].contains(&mode) {
            return Err(StoreError::invalid("mode must be spec or asset"));
        }
        self.read_project(&project_id)?;
        let asset = self.read_asset(&project_id, &asset_id).map_err(|_| {
            StoreError::new(
                "record_missing",
                format!("no asset record {asset_id} in {project_id} to route"),
            )
        })?;
        if target == "fathom" && mode == "asset" {
            return Err(StoreError::new(
                "fathom_asset_refused",
                "fathom routes are spec-only: clean-room study takes the                  specification, never the extracted asset",
            ));
        }
        if let (Some(cid), Some(taken)) =
            (asset["character_id"].as_str(), asset["lock_hash"].as_str())
        {
            let current = self
                .find_cast(&project_id, cid)
                .and_then(|cast| {
                    cast.get("identity_lock")
                        .filter(|v| !v.is_null())
                        .and_then(|lock| lock["lock_hash"].as_str().map(str::to_string))
                })
                .unwrap_or_default();
            if current != taken {
                return Err(StoreError::new(
                    "lock_stale",
                    format!(
                        "asset {asset_id} was taken under a lock that no longer stands for {cid}"
                    ),
                ));
            }
        }
        let handoff_id = format!("{asset_id}-{target}");
        let file = self
            .project_dir(&project_id)
            .join("routes")
            .join(format!("{handoff_id}.json"));
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("handoff {handoff_id} already recorded in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_handoff",
            "schema_version": 1,
            "project_id": project_id,
            "asset_id": asset_id,
            "target": target,
            "purpose": purpose,
            "mode": mode,
            "handoff_id": handoff_id,
            "envelope": envelope,
            "status": "recorded",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "asset_id": asset_id,
                "target": target,
                "handoff_id": handoff_id,
            }),
        })
    }

    /// Whether a project's genesis block stands confirmed:
    /// the latest ruling on the block's own record id is
    /// `adopt` (AST-06). No block -> not applicable
    /// (returns true: nothing to confirm).
    pub(super) fn genesis_confirmed(&self, project_id: &str) -> bool {
        let Ok(project) = self.read_project(project_id) else {
            return true;
        };
        match project["genesis"]["record_id"].as_str() {
            Some(rid) => {
                self.latest_rulings(project_id).get(rid).map(String::as_str) == Some("adopt")
            }
            None => true,
        }
    }

    /// The genesis summary `meister_project_inspect`
    /// reports (AST-06): kind, confirmation, and the seven
    /// defaults' values — or Null when the project carries
    /// no block.
    pub(super) fn genesis_summary(&self, project_id: &str, record: &Value) -> Value {
        let block = &record["genesis"];
        if block.is_null() {
            return Value::Null;
        }
        let mut defaults = serde_json::Map::new();
        for key in GENESIS_KEYS {
            defaults.insert(key.to_string(), block["defaults"][key]["value"].clone());
        }
        json!({
            "record_id": block["record_id"],
            "kind": block["kind"],
            "confirmed": self.genesis_confirmed(project_id),
            "defaults": defaults,
        })
    }

    pub fn canon_census(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let prior = match args.get("prior_state_hash") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|raw| is_hex64(raw))
                    .ok_or_else(|| {
                        StoreError::invalid("prior_state_hash must be 64 lowercase hex characters")
                    })?
                    .to_string(),
            ),
        };
        let census = Census::run(self, &project_id, prior.as_deref())?;
        if census.stale {
            Err(StoreError {
                code: "census_stale",
                message: format!(
                    "canon census for {project_id} is stale: {}",
                    census.stale_reason
                ),
                census: Some(census.body),
            })
        } else if census.unverified == 0 {
            Ok(census.body)
        } else {
            Err(StoreError {
                code: "canon_unverified",
                message: format!(
                    "canon census for {project_id}: {} of {} checks unverified",
                    census.unverified, census.checked
                ),
                census: Some(census.body),
            })
        }
    }

    /// The project's state hash: SHA-256 over the canonical JSON
    /// of every record in the project, in sorted path order.
    ///
    /// Concretely: one JSON object keyed by each record's path
    /// relative to the project directory (`project.json`,
    /// `cast/<id>.json`, ...), serialized canonically — keys
    /// sorted, compact — and hashed. Sorted keys are the sorted
    /// path order, and keying by path makes a moved record a
    /// changed state. The hash is over record content, not file
    /// bytes: key order and whitespace inside a file do not move
    /// it, any changed value does. The lock file and temp files
    /// are not records and are not covered.
    ///
    /// Fails closed: a record that cannot be read, parsed, or
    /// bounded is an error, never skipped.
    pub fn state_hash(&self, project_id: &str) -> StoreResult<String> {
        let records = self.read_records(project_id)?;
        Ok(sha256_hex(
            canonical_json(&Value::Object(records.into_iter().collect())).as_bytes(),
        ))
    }

    // ---------------------------------------------------------------
    // Shared reads
    // ---------------------------------------------------------------

    pub(super) fn read_project(&self, project_id: &str) -> StoreResult<Value> {
        read_json_file(&self.project_file(project_id))?
            .ok_or_else(|| StoreError::new("not_found", format!("project {project_id} not found")))
    }

    pub(super) fn project_ids(&self) -> StoreResult<Vec<String>> {
        let mut ids = Vec::new();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ids),
            Err(e) => return Err(StoreError::io(format!("cannot list store root: {e}"))),
        };
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("store entry: {e}")))?;
            if ids.len() >= MAX_PROJECTS_SCANNED {
                return Err(StoreError::io("store exceeds the project scan bound"));
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().join("project.json").is_file() && valid_id(&name).is_ok() {
                ids.push(name);
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Every record in a project, keyed by its path relative to
    /// the project directory: `project.json`, then each `*.json`
    /// under the `RECORD_DIRS`.
    pub(super) fn read_records(&self, project_id: &str) -> StoreResult<BTreeMap<String, Value>> {
        let mut records = BTreeMap::new();
        records.insert("project.json".to_string(), self.read_project(project_id)?);
        for dir_name in RECORD_DIRS {
            let dir = self.project_dir(project_id).join(dir_name);
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(StoreError::io(format!("cannot list {dir_name}: {e}"))),
            };
            let mut seen = 0usize;
            for entry in entries {
                let entry = entry.map_err(|e| StoreError::io(format!("{dir_name} entry: {e}")))?;
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                seen += 1;
                if seen > MAX_CAST_PER_PROJECT {
                    return Err(StoreError::io(format!(
                        "{dir_name} exceeds the per-project record bound"
                    )));
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(record) = read_json_file(&path)? {
                    records.insert(format!("{dir_name}/{name}"), record);
                }
            }
        }
        Ok(records)
    }

    pub(super) fn read_cast_records(&self, project_id: &str) -> StoreResult<Vec<Value>> {
        let dir = self.project_dir(project_id).join("cast");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(StoreError::io(format!("cannot list cast: {e}"))),
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("cast entry: {e}")))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if records.len() >= MAX_CAST_PER_PROJECT {
                return Err(StoreError::io("cast exceeds the per-project bound"));
            }
            if let Some(record) = read_json_file(&path)? {
                records.push(record);
            }
        }
        records.sort_by(|a, b| a["character_id"].as_str().cmp(&b["character_id"].as_str()));
        Ok(records)
    }
}
