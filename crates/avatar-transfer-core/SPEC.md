# SPEC — Avatar Data Transfer, recovered mechanism (estate restatement)

Derived 2026-12-19 from the decompile census (hatch
`~/workspace/gumroad-extraction-decisions-20261209/RUN2-DAYZUKE-DECOMPILE-CENSUS-20261210.md`)
and the decompiled source held in the primo seat, read as a specification
under the estate's clean-room discipline. This document is the implementation
contract; the implementation is estate-original and was written from this
spec, not from the vendor's code. The vendor's trial/licensing mechanism is
excluded by the Owner's ruling and appears nowhere in this spec.

Vocabulary is host-neutral: an **avatar** is a rooted tree of **nodes**; each
node carries a local transform (position, rotation, scale), an active flag,
and a list of **components**. A **path** identifies a node: the root's path
is the empty string; a child's path is its parent's path joined with `/`
plus the child's name (just the name directly under the root).

## 1. Options (defaults in brackets)

- copy_transforms [on]
- add_extra_objects [on] — create target nodes for unmatched source nodes
- remove_extra_objects [on] — delete unmatched target nodes (rig-protected)
- copy_components [on]
- copy_active_state [on]
- copy_materials [on]
- copy_blendshapes [on]
- copy_missing_components [off] — "safe mode" for broken components (§5)
- remove_extra_components [off]

## 2. Matching

Build the path map of both trees. A target node **matches** a source node
when (a) their paths are equal; failing that, (b) unique-name fallback: an
unmatched source node and an unmatched target node whose names are each
unique among the unmatched nodes on their own side match each other.
Ambiguous names (two or more unmatched nodes sharing a name on either side)
never match by fallback.

## 3. Structural reconciliation

**Remove extra (before adding).** The protected set is every node named by
any skinned renderer's root-bone or bone list in the target, plus each such
node's ancestors up to and including the root. Unmatched, unprotected,
non-root target nodes are deleted; only the roots of extra subtrees need
naming — deleting a subtree root deletes the subtree. Rebuild maps and
matches afterwards.

**Add missing.** Walk unmatched source nodes in increasing path depth
(parent before child). A source node whose parent is matched gets a new
target node created under the matched parent, carrying the source node's
name, local transform, layer/static/tag equivalents, and no components.
The new node is registered as matched and remembered as **created** (the
component rules in §6 treat created nodes differently). Rebuild the target
path map afterwards.

## 4. Transform and active-state copy

For every matched pair: if copy_transforms, the target root receives **only
the source root's local scale**; every other matched node receives local
position, rotation, and scale. If copy_active_state, the target node's
active flag takes the source's.

## 5. Broken (missing-script) components

If copy_components and safe mode is **off**, every target node's broken
components are removed before copying (counted as *missing removed*). If
safe mode is **on**, broken components are left in place and only counted
at the end (*missing counted*).

## 6. Component copy (per matched pair)

Components are handled per kind, by occurrence index: the n-th source
component of a kind (0-based) pairs with the n-th target component of that
kind.

A component kind is **geometry** if it is a renderer, a mesh filter, or a
mesh collider. A geometry component **references the source base** when the
mesh it points at lives in the source base's own asset (in estate terms:
the mesh's origin is the source base itself, not an external asset).
Let `src_geo` = "some source geometry component on this node references
the source base".

- **Pair exists on target:** copy the source component's values into the
  target component, but preserve the target component's own bindings:
  its mesh, root bone, bone list, local bounds, blendshape weights,
  materials, and (for an animator) its avatar asset are restored after
  the value copy. The component joins the copied list (for §8/§9).
- **No pair on target:** create the component on the target from the
  source's values — *except* a geometry component, which is created
  **only** when the target node was created by §3 *and* `src_geo` is
  false. On a pre-existing node a geometry component is never created
  (the base's own geometry setup is authoritative there; geometry only
  ever receives values into an existing pair), and on a created node it
  is withheld when the source's geometry points into the source base's
  own mesh library rather than at external assets. Non-geometry
  components are always created. A created component joins the copied
  list.

**Remove extra components** (when enabled), per node and kind: geometry
kinds are exempt; for other kinds, target occurrences beyond the source's
count of that kind are removed (counted).

## 7. Renderer data and blendshape weights (second pass, matched pairs)

- If copy_materials: the target node's first renderer's material list
  takes the source node's first renderer's material list.
- If copy_blendshapes: for each blendshape **name** in the source
  renderer's mesh, find the same name in the target renderer's mesh;
  when present, copy the weight. Name-based, never index-based (the two
  meshes may order shapes differently). Count weights copied.

## 8. Reference remapping (copied components only)

Every object reference held by a copied component is rewritten from the
source tree into the target tree:

- a node reference → the matched target node;
- a node-object reference → the matched target node;
- a component reference → the component of the same kind at the same
  occurrence index on the matched target node; if that index does not
  exist but the kind does, the first such component; if the kind does
  not exist on the target node, the reference is left unchanged;
- a reference whose target node is unmatched is left unchanged;
- asset references (meshes, materials, controllers handled by §9) are
  not node references and pass through, except as §9 provides;
- binding slots (root bone, bone list) are remapped only on components
  §6 *created*: their bindings arrived with the clone and point into
  the source. A paired component's bindings are the target's own
  objects — the original's remap lookup cannot match them, so they
  pass through untouched. (This distinction is load-bearing in an
  id-based model, where source and target ids share one space; the
  gate test pins it.)

## 9. Animation controller adaptation

Build a **path remap**: for each matched source node, source path →
the matched target node's path relative to the target root. If no path
changes, adaptation is a no-op. Otherwise, every animation controller
referenced by a copied component is cloned (once per controller) into
the output folder `<save>/AvatarDataTransfer/<target root name>` and the
clone replaces the reference:

- A plain controller is copied under the name `<name>_ADT`; its layer
  state machines are recursed (states and nested state machines); each
  state's motion is remapped: a clip is cloned (§ below), a blend tree's
  child motions are remapped recursively.
- An override controller is rebuilt over the remapped base controller;
  its overrides are re-applied with both sides' clips remapped; name
  `<name>_ADT`.
- A clip is cloned under `<name>_ADT` (once per clip, cached); every
  curve binding — float curves and object-reference curves alike — whose
  path appears in the path remap with a different value is moved to the
  new path, curve data unchanged.
- A controller with no backing asset (runtime-only) is returned
  unchanged.

## 10. Humanoid rig autofix

**Name normalization:** keep only letters and digits, lowercased
(`"mixamorig:Left_Arm "` → `"mixamorigleftarm"`).

**Score** of a source mapping entry (human bone name `h`, source bone
name `b`): normalize both; if either is empty → 0; if equal → 100; if
either contains the other → 50; otherwise → 1.

**Build the target mapping.** Inputs: the source mapping, the target's
automatic mapping (human name → bone name guesses), and the target
skeleton's bone-name set. Process source entries in **descending score**
order (stable for ties). Each target bone may be claimed once. For each
source entry: the candidate is the entry's own bone name when it exists
in the target skeleton and is unclaimed; otherwise the automatic
mapping's bone name for that human bone, when it exists in the skeleton
and is unclaimed; otherwise the entry is **skipped with a warning**. A
kept entry takes its human name and joint limits from the source entry
and its bone name from the winning candidate. The rig-parameter block
(twists, stretches, feet spacing, translation-DoF flag) is copied from
the source rig description wholesale.

## 11. Armature scale diagnosis

The **armature** of an avatar is the topmost node of the first skinned
renderer's root-bone chain — the root bone walked up until its parent is
the avatar root. When the ratio max/min of the two avatars' armature
`|scale.x|` is **≥ 10**, the pair is flagged: the target's import was
unit-converted differently from the source's. The vendor tool's cure
(flipping the importer's file-units flag) is host-surface plumbing; the
estate surface reports the diagnosis and the ratio (§12 in the crate's
report) and leaves the importer's unit handling to the host.

## 12. Report

The transfer reports counts: transforms copied, components copied,
components removed, renderers updated, blendshape weights copied,
missing components removed, missing components counted (safe mode), plus
the created/deleted node paths, the remapped-controller output paths,
and the armature-scale diagnosis when it fires.
