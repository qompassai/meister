# Touch map — ai-mcp-mcp-skill-async-develop-meister

What this skill touches across the estate, extracted from the
bundle's own text. Paths use $-variable form wherever a variable
form exists (path-variable convention, 2026-12-20) and are
machine-named (hatch / primo) where a concrete path remains.

mcp_servers:
  - meister
mcp_tools:
  - meister_accessibility_check
  - meister_account_inspect
  - meister_account_register
  - meister_account_verify
  - meister_asset_chain_get
  - meister_asset_intake
  - meister_asset_route
  - meister_avatar_transfer
  - meister_canon_check
  - meister_cast_add
  - meister_cast_lock
  - meister_channel_list
  - meister_content_summary
  - meister_defect_record
  - meister_dialogue_author
  - meister_dialogue_get
  - meister_dialogue_import_ink
  - meister_emit
  - meister_lane_check
  - meister_level_compose
  - meister_playtest_define
  - meister_playtest_generate
  - meister_preflight_run
  - meister_project_create
  - meister_project_inspect
  - meister_project_list
  - meister_rating_record
  - meister_reaction_set
  - meister_release_prepare
  - meister_replay_check
  - meister_scene_define
  - meister_scene_timing_get
  - meister_scene_validate
  - meister_sprite_get
  - meister_sprite_register
  - meister_story_define
  - meister_system_define
  - meister_tables_define
  - meister_tables_export
  - meister_tables_validate
  - meister_verdict_record
binaries:
  - meister
paths_read:
  - /opt/meister/bin/meister (machine: primo)
  - /opt/meister/config/ (machine: primo)
  - /opt/meister/specs/agent-card.json (machine: primo)
  - /opt/meister/specs/server.json (machine: primo)
paths_written:
  - $HOME/.GH/Qompass/meister (machine: hatch or primo (mirror trees exist on both))
  - /opt/meister (machine: primo)
  - /opt/meister/specs/ (machine: primo)
processes_services:
  - none named in the bundle text
sibling_skills:
  - ai-mcp-mcp-skill-async-verify-publish (SK-0017)
external_services:
  - github.com

provenance:
  generated_from: bundle text (text-extracted)
  sources: SKILL.md, references/live-census-20261219.md, skill-card.md
  date: 2026-12-20
  verification: pending batch spot-verification

provisioning:
  generated: 2026-12-20, skill-flakes tranche, from this map's binaries field
  rows:
    - binary: meister
      provisioned_by: mcp-server
