//! The typed facade: every meister workflow the hand surface
//! drives, named once, over the stdio client. The facade holds
//! no game logic — each method assembles the tool's documented
//! arguments (the lane provenance envelope rides every write),
//! calls the server, and returns its body. This is the same
//! surface an MCP client sees; the console adds nothing and
//! hides nothing (the `call` escape hatch in `command` reaches
//! any tool with raw arguments).

use serde_json::{Value, json};

use crate::client::{ConsoleError, StdioClient};

/// Provenance the console stamps on every write, per the lane
/// gate's envelope: a hand surface is a lane citizen, not a
/// back door. `record_id`s are minted per write
/// (`console-<n>`); the server's gate validates the rest.
#[derive(Debug, Clone)]
pub struct Envelope {
    /// `origin_lane` for every record the console writes.
    pub origin_lane: String,
    /// `content_label` for every record the console writes.
    pub content_label: String,
    /// `evidence` string: where this surface's claims come from.
    pub evidence: String,
    next: u64,
}

impl Envelope {
    pub fn new(origin_lane: &str, content_label: &str) -> Self {
        Envelope {
            origin_lane: origin_lane.to_string(),
            content_label: content_label.to_string(),
            evidence: "meister-console hand surface".to_string(),
            next: 0,
        }
    }

    /// The envelope object for one write, with a fresh record id.
    pub fn stamp(&mut self) -> Value {
        self.next += 1;
        json!({
            "record_id": format!("console-{}", self.next),
            "origin_lane": self.origin_lane,
            "content_label": self.content_label,
            "evidence": self.evidence,
        })
    }
}

/// The facade over one server session.
pub struct Facade {
    client: StdioClient,
    envelope: Envelope,
}

impl Facade {
    pub fn new(client: StdioClient, envelope: Envelope) -> Self {
        Facade { client, envelope }
    }

    /// `(name, version)` of the connected server, once started.
    pub fn server_info(&self) -> Option<&(String, String)> {
        self.client.server_info.as_ref()
    }

    /// Force the session open (spawns the server + discover).
    pub fn connect(&mut self) -> Result<(), ConsoleError> {
        self.client.ensure_started()
    }

    /// Every tool the server's profile serves.
    pub fn tools(&mut self) -> Result<Value, ConsoleError> {
        self.client.list_tools()
    }

    /// One raw tool call — the full-precision escape hatch.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Result<Value, ConsoleError> {
        self.client.call_tool(tool, arguments)
    }

    /// A write call: the provenance envelope rides nested
    /// under the arguments' `envelope` key - the wire shape
    /// every meister client uses. A caller-supplied envelope
    /// wins (a raw caller can name its own provenance).
    fn write(&mut self, tool: &str, mut arguments: Value) -> Result<Value, ConsoleError> {
        let stamp = self.envelope.stamp();
        if let Some(args) = arguments.as_object_mut() {
            args.entry("envelope".to_string()).or_insert(stamp);
        }
        self.client.call_tool(tool, arguments)
    }

    // — projects ————————————————————————————————————————

    pub fn project_list(&mut self) -> Result<Value, ConsoleError> {
        self.client
            .call_tool("meister_project_list", json!({"limit": 100}))
    }

    pub fn project_inspect(&mut self, project_id: &str) -> Result<Value, ConsoleError> {
        self.client
            .call_tool("meister_project_inspect", json!({"project_id": project_id}))
    }

    pub fn project_create(
        &mut self,
        project_id: &str,
        name: &str,
        engine: &str,
        genre_pack: &str,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_project_create",
            json!({
                "project_id": project_id, "name": name, "engine": engine,
                "genre_pack": genre_pack,
            }),
        )
    }

    // — cast & narrative ————————————————————————————————

    /// `identity` is the tool's free identity object, verbatim.
    pub fn cast_add(
        &mut self,
        project_id: &str,
        character_id: &str,
        identity: Value,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_cast_add",
            json!({"project_id": project_id, "character_id": character_id, "identity": identity}),
        )
    }

    /// `lock` is the full identity-lock object, verbatim.
    pub fn cast_lock(
        &mut self,
        project_id: &str,
        character_id: &str,
        lock: Value,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_cast_lock",
            json!({"project_id": project_id, "character_id": character_id, "lock": lock}),
        )
    }

    pub fn reaction_set(
        &mut self,
        project_id: &str,
        character_id: &str,
        emotion: &str,
        posture: &str,
        gesture: &str,
        stance: &str,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_reaction_set",
            json!({
                "project_id": project_id, "character_id": character_id,
                "emotion": emotion, "posture": posture, "gesture": gesture, "stance": stance,
            }),
        )
    }

    /// `args` carries the tool's remaining arguments (`beats`).
    pub fn story_define(
        &mut self,
        project_id: &str,
        arc_id: &str,
        mut args: Value,
    ) -> Result<Value, ConsoleError> {
        if let Some(obj) = args.as_object_mut() {
            obj.insert("project_id".to_string(), json!(project_id));
            obj.insert("arc_id".to_string(), json!(arc_id));
        }
        self.write("meister_story_define", args)
    }

    /// `args` carries the tool's remaining arguments (`lines`).
    pub fn dialogue_author(
        &mut self,
        project_id: &str,
        dialogue_id: &str,
        mut args: Value,
    ) -> Result<Value, ConsoleError> {
        if let Some(obj) = args.as_object_mut() {
            obj.insert("project_id".to_string(), json!(project_id));
            obj.insert("dialogue_id".to_string(), json!(dialogue_id));
        }
        self.write("meister_dialogue_author", args)
    }

    pub fn dialogue_get(
        &mut self,
        project_id: &str,
        dialogue_id: &str,
    ) -> Result<Value, ConsoleError> {
        self.client.call_tool(
            "meister_dialogue_get",
            json!({"project_id": project_id, "dialogue_id": dialogue_id}),
        )
    }

    // — systems & scenes ————————————————————————————————

    /// `args` carries the kind's spec fields (schedule / flags /
    /// progression_dag / economy / state_machine / minigame).
    pub fn system_define(
        &mut self,
        project_id: &str,
        system_id: &str,
        kind: &str,
        mut args: Value,
    ) -> Result<Value, ConsoleError> {
        if let Some(obj) = args.as_object_mut() {
            obj.insert("project_id".to_string(), json!(project_id));
            obj.insert("system_id".to_string(), json!(system_id));
            obj.insert("kind".to_string(), json!(kind));
        }
        self.write("meister_system_define", args)
    }

    /// `args` carries `graph` (and optional `stage` /
    /// `timing_reference`).
    pub fn scene_define(
        &mut self,
        project_id: &str,
        scene_id: &str,
        mut args: Value,
    ) -> Result<Value, ConsoleError> {
        if let Some(obj) = args.as_object_mut() {
            obj.insert("project_id".to_string(), json!(project_id));
            obj.insert("scene_id".to_string(), json!(scene_id));
        }
        self.write("meister_scene_define", args)
    }

    pub fn scene_validate(
        &mut self,
        project_id: &str,
        scene_id: &str,
    ) -> Result<Value, ConsoleError> {
        self.client.call_tool(
            "meister_scene_validate",
            json!({"project_id": project_id, "scene_id": scene_id}),
        )
    }

    /// `args` carries `layout` (and optional `triggers`).
    pub fn level_compose(
        &mut self,
        project_id: &str,
        level_id: &str,
        mut args: Value,
    ) -> Result<Value, ConsoleError> {
        if let Some(obj) = args.as_object_mut() {
            obj.insert("project_id".to_string(), json!(project_id));
            obj.insert("level_id".to_string(), json!(level_id));
        }
        self.write("meister_level_compose", args)
    }

    // — QA (Rung 6, real since the seam build) ———————————

    pub fn rating_record(
        &mut self,
        project_id: &str,
        scheme: &str,
        rating: &str,
        descriptors: &[String],
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_rating_record",
            json!({
                "project_id": project_id, "scheme": scheme, "rating": rating,
                "descriptors": descriptors,
            }),
        )
    }

    pub fn accessibility_check(&mut self, project_id: &str) -> Result<Value, ConsoleError> {
        self.client.call_tool(
            "meister_accessibility_check",
            json!({"project_id": project_id}),
        )
    }

    pub fn content_summary(&mut self, project_id: &str) -> Result<Value, ConsoleError> {
        self.client
            .call_tool("meister_content_summary", json!({"project_id": project_id}))
    }

    /// `script` is the whole playtest script object, verbatim.
    pub fn playtest_define(
        &mut self,
        project_id: &str,
        playtest_id: &str,
        script: Value,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_playtest_define",
            json!({"project_id": project_id, "playtest_id": playtest_id, "script": script}),
        )
    }

    pub fn replay_check(
        &mut self,
        project_id: &str,
        playtest_id: &str,
    ) -> Result<Value, ConsoleError> {
        self.client.call_tool(
            "meister_replay_check",
            json!({"project_id": project_id, "playtest_id": playtest_id}),
        )
    }

    pub fn defect_record(
        &mut self,
        project_id: &str,
        defect_id: &str,
        state_ref: &str,
        summary: &str,
        severity: Option<&str>,
    ) -> Result<Value, ConsoleError> {
        let mut args = json!({
            "project_id": project_id, "defect_id": defect_id,
            "state_ref": state_ref, "summary": summary,
        });
        if let Some(severity) = severity {
            args["severity"] = json!(severity);
        }
        self.write("meister_defect_record", args)
    }

    /// `subjects` is the pack's subject array, verbatim;
    /// `screenshots` (QA-08 specs) rides when supplied.
    pub fn verdict_record(
        &mut self,
        project_id: &str,
        pack_id: &str,
        ruling: &str,
        decision_ref: &str,
        subjects: Value,
        screenshots: Option<Value>,
    ) -> Result<Value, ConsoleError> {
        let mut args = json!({
            "project_id": project_id, "pack_id": pack_id, "ruling": ruling,
            "decision_ref": decision_ref, "subjects": subjects,
        });
        if let Some(screenshots) = screenshots {
            args["screenshots"] = screenshots;
        }
        self.write("meister_verdict_record", args)
    }

    // — release (Rung 8, real since the seam build) —————

    pub fn channel_list(&mut self) -> Result<Value, ConsoleError> {
        self.client.call_tool("meister_channel_list", json!({}))
    }

    pub fn account_register(
        &mut self,
        channel: &str,
        account_id: &str,
        credential_kind: &str,
        value_location: &str,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_account_register",
            json!({
                "channel": channel, "account_id": account_id,
                "credential_kind": credential_kind, "value_location": value_location,
            }),
        )
    }

    pub fn account_inspect(
        &mut self,
        channel: &str,
        account_id: &str,
    ) -> Result<Value, ConsoleError> {
        self.client.call_tool(
            "meister_account_inspect",
            json!({"channel": channel, "account_id": account_id}),
        )
    }

    pub fn account_verify(
        &mut self,
        channel: &str,
        account_id: &str,
    ) -> Result<Value, ConsoleError> {
        self.client.call_tool(
            "meister_account_verify",
            json!({"channel": channel, "account_id": account_id}),
        )
    }

    pub fn preflight_run(
        &mut self,
        project_id: &str,
        channel: &str,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_preflight_run",
            json!({"project_id": project_id, "channel": channel}),
        )
    }

    pub fn release_prepare(
        &mut self,
        project_id: &str,
        channel: &str,
    ) -> Result<Value, ConsoleError> {
        self.write(
            "meister_release_prepare",
            json!({"project_id": project_id, "channel": channel}),
        )
    }
}
