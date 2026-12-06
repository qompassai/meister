//! physics-core — the estate's shared-core physics layer over rapier3d.
//!
//! Adopted 2026-12-06 (decision walk items 2 + 37) as the shared-core
//! physics organ for torogao/lumen-class consumers, under two contract
//! terms the determinism spike (rapier-spike-20261206/RECORD.md) proved
//! necessary and sufficient:
//!
//! 1. **Canonical insertion order.** Bodies, colliders and joints enter
//!    the Rapier world sorted by stable entity id — never in spawn or
//!    discovery order. Rapier's simulation is bit-identical across
//!    machines for a *fixed construction sequence*; permuting insertion
//!    order diverges in every configuration, enhanced-determinism
//!    included. This crate makes the canonical sequence the only
//!    sequence: consumers queue spawns in any order they like, and
//!    [`PhysicsCore::flush`] inserts them sorted by id.
//! 2. **`enhanced-determinism` ships ON.** The pin below compiles
//!    rapier3d 0.36.1 with the feature; there is no switch to turn it
//!    off. (A diagnostic ordering-off mode exists solely so the
//!    determinism battery can run its control arm; it changes only
//!    insertion order, never the feature set.)
//!
//! The crate is engine-agnostic by construction: it depends on rapier3d
//! and nothing else. Each consumer bundles the crate and writes its own
//! thin adapter (ECS → queue → readback). Per the lumen/torogao
//! independence pattern, this crate must never grow a dependency on an
//! engine or on a sibling title.
//!
//! Dual use: every operation is an ordinary function call with exact
//! parameters (code-precise, deterministic, inspectable), and the same
//! calls are what a human drives from a test harness — see the battery
//! binary in the bevy-adapter seat crate, which is a worked example.

use rapier3d::prelude::*;
use std::collections::BTreeMap;

pub use rapier3d::prelude::{Rotation, Vector};

/// Stable entity id. The consumer owns id allocation; the core owns
/// insertion order (ascending id at flush time, when canonical ordering
/// is on).
pub type StableId = u64;

/// The fixed simulation step. The determinism contract is stated at
/// this dt; the core does not expose a variable timestep.
pub const FIXED_DT: f32 = 1.0 / 60.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BodyKind {
    Dynamic,
    Fixed,
}

#[derive(Clone, Copy, Debug)]
pub enum ShapeDesc {
    Cuboid { hx: f32, hy: f32, hz: f32 },
    Ball { r: f32 },
    CapsuleY { half_height: f32, r: f32 },
}

/// Everything needed to construct one body + its single collider.
/// `density`/`restitution` are `Option` because the underlying builder
/// defaults are part of the measured construction sequence: `None`
/// means "do not touch the builder default", exactly.
#[derive(Clone, Copy, Debug)]
pub struct BodyDesc {
    pub kind: BodyKind,
    pub shape: ShapeDesc,
    pub translation: Vector,
    /// Scaled-axis rotation (axis × angle), the form
    /// `RigidBodyBuilder::rotation` takes.
    pub rotation_axis_angle: Vector,
    pub density: Option<f32>,
    pub friction: f32,
    pub restitution: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub enum JointDesc {
    Spherical {
        a: StableId,
        b: StableId,
        anchor_a: Vector,
        anchor_b: Vector,
    },
}

impl JointDesc {
    fn sort_key(&self) -> (StableId, StableId) {
        match *self {
            JointDesc::Spherical { a, b, .. } => (a, b),
        }
    }
}

/// Readback state for one live body.
#[derive(Clone, Copy, Debug)]
pub struct BodyState {
    pub translation: Vector,
    pub rotation: Rotation,
    pub linvel: Vector,
    pub angvel: Vector,
}

/// The physics layer: one Rapier `PhysicsWorld`, a spawn/despawn/joint
/// queue, and the id → handle map.
pub struct PhysicsCore {
    world: PhysicsWorld,
    canonical_ordering: bool,
    pending_spawns: Vec<(StableId, BodyDesc)>,
    pending_joints: Vec<JointDesc>,
    pending_despawns: Vec<StableId>,
    handles: BTreeMap<StableId, RigidBodyHandle>,
    insertion_order: Vec<StableId>,
    dropped_spawns: usize,
    dropped_joints: usize,
}

impl Default for PhysicsCore {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsCore {
    pub fn new() -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = FIXED_DT;
        PhysicsCore {
            world,
            canonical_ordering: true,
            pending_spawns: Vec::new(),
            pending_joints: Vec::new(),
            pending_despawns: Vec::new(),
            handles: BTreeMap::new(),
            insertion_order: Vec::new(),
            dropped_spawns: 0,
            dropped_joints: 0,
        }
    }

    /// Canonical insertion ordering (contract term 1). On by default.
    /// Turning it off is a battery/control act: spawns then insert in
    /// arrival order, which the spike measured to diverge.
    pub fn set_canonical_ordering(&mut self, on: bool) {
        self.canonical_ordering = on;
    }

    pub fn canonical_ordering(&self) -> bool {
        self.canonical_ordering
    }

    /// Queue a body for insertion at the next flush/step. Arrival order
    /// is irrelevant when canonical ordering is on. A spawn whose id is
    /// already live (or already queued) is dropped and counted — spawn
    /// is not an update channel; despawn first if replacement is meant.
    pub fn queue_spawn(&mut self, id: StableId, desc: BodyDesc) {
        if self.handles.contains_key(&id)
            || self.pending_spawns.iter().any(|(q, _)| *q == id)
        {
            self.dropped_spawns += 1;
            return;
        }
        self.pending_spawns.push((id, desc));
    }

    /// Queue a joint for insertion at the next flush/step. Joints
    /// insert after all bodies of the same flush, sorted by (a, b)
    /// when canonical ordering is on. A joint naming a body that is
    /// not live at flush time is dropped and counted.
    pub fn queue_joint(&mut self, joint: JointDesc) {
        self.pending_joints.push(joint);
    }

    /// Queue a body (with its colliders and joints) for removal at the
    /// next flush/step.
    pub fn queue_despawn(&mut self, id: StableId) {
        self.pending_despawns.push(id);
    }

    /// Drain the queues into the world: despawns first, then bodies,
    /// then joints — each in canonical id order when canonical
    /// ordering is on, in arrival order when it is off.
    pub fn flush(&mut self) {
        if self.canonical_ordering {
            self.pending_despawns.sort_unstable();
            self.pending_spawns.sort_by_key(|(id, _)| *id);
            self.pending_joints.sort_by_key(|j| j.sort_key());
        }
        let despawns = std::mem::take(&mut self.pending_despawns);
        for id in despawns {
            if let Some(handle) = self.handles.remove(&id) {
                self.world.remove_body(handle);
            }
        }
        let spawns = std::mem::take(&mut self.pending_spawns);
        for (id, desc) in spawns {
            let builder = if desc.kind == BodyKind::Dynamic {
                RigidBodyBuilder::dynamic()
            } else {
                RigidBodyBuilder::fixed()
            }
            .translation(desc.translation)
            .rotation(desc.rotation_axis_angle)
            .user_data(id as u128);
            let mut collider = match desc.shape {
                ShapeDesc::Cuboid { hx, hy, hz } => ColliderBuilder::cuboid(hx, hy, hz),
                ShapeDesc::Ball { r } => ColliderBuilder::ball(r),
                ShapeDesc::CapsuleY { half_height, r } => {
                    ColliderBuilder::capsule_y(half_height, r)
                }
            }
            .friction(desc.friction);
            if let Some(d) = desc.density {
                collider = collider.density(d);
            }
            if let Some(rest) = desc.restitution {
                collider = collider.restitution(rest);
            }
            let (handle, _) = self.world.insert(builder, collider);
            self.handles.insert(id, handle);
            self.insertion_order.push(id);
        }
        let joints = std::mem::take(&mut self.pending_joints);
        for joint in joints {
            match joint {
                JointDesc::Spherical {
                    a,
                    b,
                    anchor_a,
                    anchor_b,
                } => {
                    if let (Some(&ha), Some(&hb)) =
                        (self.handles.get(&a), self.handles.get(&b))
                    {
                        self.world.insert_impulse_joint(
                            ha,
                            hb,
                            SphericalJointBuilder::new()
                                .local_anchor1(anchor_a)
                                .local_anchor2(anchor_b),
                        );
                    } else {
                        self.dropped_joints += 1;
                    }
                }
            }
        }
    }

    /// Flush pending queue operations, then advance exactly one fixed
    /// step (dt = 1/60).
    pub fn step(&mut self) {
        self.flush();
        self.world.step();
    }

    pub fn body_state(&self, id: StableId) -> Option<BodyState> {
        let handle = self.handles.get(&id)?;
        let body = self.world.bodies.get(*handle)?;
        Some(BodyState {
            translation: body.translation(),
            rotation: *body.rotation(),
            linvel: body.linvel(),
            angvel: body.angvel(),
        })
    }

    pub fn is_live(&self, id: StableId) -> bool {
        self.handles.contains_key(&id)
    }

    /// All live bodies (dynamic + fixed).
    pub fn body_count(&self) -> usize {
        self.handles.len()
    }

    pub fn dynamic_body_count(&self) -> usize {
        self.collect_state().len()
    }

    /// The order bodies actually entered the world, in insertion
    /// sequence. Diagnostic surface for the determinism battery: with
    /// canonical ordering on this is ascending id regardless of
    /// arrival order; with it off it is arrival order.
    pub fn insertion_order(&self) -> &[StableId] {
        &self.insertion_order
    }

    pub fn dropped_spawns(&self) -> usize {
        self.dropped_spawns
    }

    pub fn dropped_joints(&self) -> usize {
        self.dropped_joints
    }

    /// Full dynamic-body state, sorted by stable id: for each body its
    /// id and 13 reals (translation xyz, rotation xyzw, linvel xyz,
    /// angvel xyz). The collection order is insertion-order invariant
    /// by construction — the same discipline the determinism spike
    /// hashed.
    pub fn collect_state(&self) -> Vec<(StableId, [f32; 13])> {
        let mut out: Vec<(StableId, [f32; 13])> = Vec::new();
        for (id, handle) in &self.handles {
            let body = match self.world.bodies.get(*handle) {
                Some(b) => b,
                None => continue,
            };
            if !body.is_dynamic() {
                continue;
            }
            let t = body.translation();
            let rot = body.rotation().to_array();
            let lv = body.linvel();
            let av = body.angvel();
            out.push((
                *id,
                [
                    t.x, t.y, t.z, rot[0], rot[1], rot[2], rot[3], lv.x, lv.y, lv.z, av.x,
                    av.y, av.z,
                ],
            ));
        }
        out
    }

    /// FNV-1a over the full dynamic state (id + 13 reals per body,
    /// bodies sorted by id) — byte-for-byte the spike's hash
    /// discipline, so battery hashes are directly comparable to the
    /// library spike's checkpoints.
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::new();
        for (id, vals) in self.collect_state() {
            h.u64v(id);
            for v in vals {
                h.real(v);
            }
        }
        h.0
    }
}

struct Fnv(u64);
impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf29ce484222325)
    }
    fn byte(&mut self, b: u8) {
        self.0 ^= b as u64;
        self.0 = self.0.wrapping_mul(0x100000001b3);
    }
    fn real(&mut self, x: f32) {
        self.u64v(x.to_bits() as u64);
    }
    fn u64v(&mut self, v: u64) {
        for i in 0..8 {
            self.byte((v >> (i * 8)) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ball(y: f32) -> BodyDesc {
        BodyDesc {
            kind: BodyKind::Dynamic,
            shape: ShapeDesc::Ball { r: 0.35 },
            translation: Vector::new(0.0, y, 0.0),
            rotation_axis_angle: Vector::new(0.0, 0.0, 0.0),
            density: Some(1.0),
            friction: 0.5,
            restitution: Some(0.3),
        }
    }

    #[test]
    fn canonical_flush_inserts_sorted_regardless_of_arrival() {
        let mut core = PhysicsCore::new();
        for id in [7u64, 1, 42, 3] {
            core.queue_spawn(id, ball(5.0));
        }
        core.flush();
        assert_eq!(core.insertion_order(), &[1, 3, 7, 42]);
        assert_eq!(core.body_count(), 4);
    }

    #[test]
    fn ordering_off_inserts_in_arrival_order() {
        let mut core = PhysicsCore::new();
        core.set_canonical_ordering(false);
        for id in [7u64, 1, 42, 3] {
            core.queue_spawn(id, ball(5.0));
        }
        core.flush();
        assert_eq!(core.insertion_order(), &[7, 1, 42, 3]);
    }

    #[test]
    fn despawn_removes_body_and_state() {
        let mut core = PhysicsCore::new();
        core.queue_spawn(1, ball(5.0));
        core.queue_spawn(2, ball(6.0));
        core.step();
        assert!(core.body_state(2).is_some());
        core.queue_despawn(2);
        core.step();
        assert!(core.body_state(2).is_none());
        assert_eq!(core.dynamic_body_count(), 1);
    }

    #[test]
    fn duplicate_spawn_is_dropped_not_duplicated() {
        let mut core = PhysicsCore::new();
        core.queue_spawn(1, ball(5.0));
        core.queue_spawn(1, ball(9.0));
        core.flush();
        assert_eq!(core.body_count(), 1);
        assert_eq!(core.dropped_spawns(), 1);
    }
}
