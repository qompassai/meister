//! End-to-end gate: a configured avatar on base A is transferred onto
//! base B — different armature name and scale, reordered blendshapes,
//! an accessory the target lacks, junk the target must lose, and a rig
//! subtree that deletion must not touch. Every expectation below is
//! computed by hand from SPEC.md, not from the implementation.

use avatar_transfer_core::*;

fn node(name: &str) -> Node {
    Node::new(name)
}

fn smr(
    mesh: usize,
    root_bone: usize,
    bones: &[usize],
    weights: &[f32],
    materials: &[u32],
) -> Component {
    let mut c = Component::new(CompKind::SkinnedMeshRenderer);
    c.mesh = Some(mesh);
    c.root_bone = Some(root_bone);
    c.bones = bones.to_vec();
    c.blend_weights = weights.to_vec();
    c.materials = materials.to_vec();
    c
}

struct Fixture {
    source: Avatar,
    target: Avatar,
    assets: Assets,
    fx: usize,
    wave: usize,
}

fn fixture() -> Fixture {
    let mut assets = Assets::new();
    let face = assets.add_mesh(Mesh::new(
        "FaceMesh",
        MeshOrigin::External(42),
        &["Smile", "Blink"],
    ));
    let hat_mesh = assets.add_mesh(Mesh::new("HatMesh", MeshOrigin::External(43), &[]));
    let base_body = assets.add_mesh(Mesh::new("BaseBody", MeshOrigin::SourceBase, &[]));
    let face_b = assets.add_mesh(Mesh::new(
        "FaceMeshB",
        MeshOrigin::SourceBase,
        &["Blink", "Smile"],
    ));
    let base_body_b = assets.add_mesh(Mesh::new("BaseBodyB", MeshOrigin::SourceBase, &[]));

    let wave = assets.add_clip(Clip {
        name: "wave".to_string(),
        bindings: vec![
            Binding {
                path: "Armature/Hips/Spine/Chest/RightArm".into(),
                property: "m_LocalPosition.x".into(),
                object_ref: false,
                data: vec![0.0, 1.0],
            },
            Binding {
                path: "Armature/Hips".into(),
                property: "m_LocalRotation.y".into(),
                object_ref: false,
                data: vec![0.5],
            },
            Binding {
                path: "Hat".into(),
                property: "m_IsActive".into(),
                object_ref: true,
                data: vec![],
            },
            Binding {
                path: "Armature/Ghost".into(),
                property: "m_LocalPosition.x".into(),
                object_ref: false,
                data: vec![2.0],
            },
        ],
    });
    let mut fx = Controller::new("FX");
    fx.layers.push(Layer {
        state_machine: StateMachine {
            states: vec![
                State {
                    name: "Wave".into(),
                    motion: Motion::Clip(wave),
                },
                State {
                    name: "Idle".into(),
                    motion: Motion::BlendTree(vec![Motion::Clip(wave), Motion::None]),
                },
            ],
            children: vec![StateMachine {
                states: vec![State {
                    name: "Nested".into(),
                    motion: Motion::Clip(wave),
                }],
                children: vec![],
            }],
        },
    });
    let fx = assets.add_controller(fx);

    // ---- Source avatar (base A) ----
    let mut source = Avatar::new("SourceAvatar", "SourceAvatar");
    source.node_mut(source.root).scale = [2.0, 2.0, 2.0];
    source.node_mut(source.root).position = [9.0, 9.0, 9.0];
    let mut animator = Component::new(CompKind::Animator);
    animator.avatar_asset = Some(7);
    animator.controller = Some(fx);
    animator
        .fields
        .push(("speed".into(), FieldValue::Float(1.5)));
    source.node_mut(source.root).components.push(animator);

    let armature = source.add_node(source.root, node("Armature"));
    let hips = source.add_node(armature, node("Hips"));
    source.node_mut(hips).position = [0.0, 1.0, 0.0];
    let spine = source.add_node(hips, node("Spine"));
    let chest = source.add_node(spine, node("Chest"));
    let neck = source.add_node(chest, node("Neck"));
    let head = source.add_node(neck, node("Head"));
    let left_arm = source.add_node(chest, node("LeftArm"));
    source.node_mut(left_arm).position = [0.2, 0.1, 0.0];
    let left_fore = source.add_node(left_arm, node("LeftForeArm"));
    let _left_hand = source.add_node(left_fore, node("LeftHand"));
    let right_arm = source.add_node(chest, node("RightArm"));
    let right_fore = source.add_node(right_arm, node("RightForeArm"));
    let _right_hand = source.add_node(right_fore, node("RightHand"));
    let left_leg = source.add_node(hips, node("LeftLeg"));
    let _left_foot = source.add_node(left_leg, node("LeftFoot"));
    let right_leg = source.add_node(hips, node("RightLeg"));
    let _right_foot = source.add_node(right_leg, node("RightFoot"));
    let tail = source.add_node(armature, node("Tail"));
    source.node_mut(tail).active = false;

    let bones: Vec<usize> = (2..=17).collect();
    let mut head_smr = smr(face, hips, &bones, &[80.0, 20.0], &[11]);
    head_smr.fields.push(("quality".into(), FieldValue::Int(3)));
    source.node_mut(head).components.push(head_smr);
    let mut head_filter = Component::new(CompKind::MeshFilter);
    head_filter.mesh = Some(hat_mesh);
    source.node_mut(head).components.push(head_filter);
    let mut face_driver = Component::generic("FaceDriver");
    face_driver
        .fields
        .push(("drive".into(), FieldValue::Float(0.5)));
    source.node_mut(head).components.push(face_driver);

    let hat = source.add_node(source.root, node("Hat"));
    source.node_mut(hat).position = [0.0, 2.2, 0.0];
    let mut hat_filter = Component::new(CompKind::MeshFilter);
    hat_filter.mesh = Some(hat_mesh);
    source.node_mut(hat).components.push(hat_filter);
    let mut hat_renderer = Component::new(CompKind::MeshRenderer);
    hat_renderer.materials = vec![12];
    source.node_mut(hat).components.push(hat_renderer);
    let mut prop = Component::generic("Prop");
    prop.fields
        .push(("attach".into(), FieldValue::Ref(Ref::Node(head))));
    prop.fields.push((
        "face".into(),
        FieldValue::Ref(Ref::Component {
            node: head,
            index: 0,
        }),
    ));
    prop.fields.push((
        "filter".into(),
        FieldValue::Ref(Ref::Component {
            node: head,
            index: 1,
        }),
    ));
    source.node_mut(hat).components.push(prop);

    let body = source.add_node(source.root, node("Body"));
    let mut body_smr = smr(base_body, hips, &[hips], &[], &[13]);
    body_smr
        .fields
        .push(("bodyField".into(), FieldValue::Int(1)));
    source.node_mut(body).components.push(body_smr);

    // ---- Target avatar (base B) ----
    let mut target = Avatar::new("TargetAvatar", "TargetAvatar");
    let mut t_animator = Component::new(CompKind::Animator);
    t_animator.avatar_asset = Some(9);
    t_animator
        .fields
        .push(("speed".into(), FieldValue::Float(0.25)));
    target.node_mut(target.root).components.push(t_animator);

    let junk_leaf = target.add_node(target.root, node("JunkLeaf"));
    let junk_prop = target.add_node(target.root, node("JunkProp"));
    let extra_bone = target.add_node(junk_prop, node("ExtraBone"));
    let rig = target.add_node(target.root, node("Rig"));
    target.node_mut(rig).scale = [100.0, 100.0, 100.0];
    let t_hips = target.add_node(rig, node("Hips"));
    target.node_mut(t_hips).position = [0.0, 0.9, 0.0];
    let t_spine = target.add_node(t_hips, node("Spine"));
    let t_chest = target.add_node(t_spine, node("Chest"));
    let t_neck = target.add_node(t_chest, node("Neck"));
    let t_head = target.add_node(t_neck, node("Head"));
    let t_left_arm = target.add_node(t_chest, node("LeftArm"));
    let t_left_fore = target.add_node(t_left_arm, node("LeftForeArm"));
    let t_left_hand = target.add_node(t_left_fore, node("LeftHand"));
    let t_right_arm = target.add_node(t_chest, node("RightArm"));
    let t_right_fore = target.add_node(t_right_arm, node("RightForeArm"));
    let t_right_hand = target.add_node(t_right_fore, node("RightHand"));
    let t_left_leg = target.add_node(t_hips, node("LeftLeg"));
    let t_left_foot = target.add_node(t_left_leg, node("LeftFoot"));
    let t_right_leg = target.add_node(t_hips, node("RightLeg"));
    let t_right_foot = target.add_node(t_right_leg, node("RightFoot"));
    let t_tail = target.add_node(t_hips, node("Tail"));

    let t_bones = vec![
        t_hips,
        t_spine,
        t_chest,
        t_neck,
        t_head,
        t_left_arm,
        t_left_fore,
        t_left_hand,
        t_right_arm,
        t_right_fore,
        t_right_hand,
        t_left_leg,
        t_left_foot,
        t_right_leg,
        t_right_foot,
        t_tail,
        extra_bone,
    ];
    let mut t_head_smr = smr(face_b, t_hips, &t_bones, &[5.0, 5.0], &[99]);
    t_head_smr
        .fields
        .push(("quality".into(), FieldValue::Int(1)));
    target.node_mut(t_head).components.push(t_head_smr);

    let t_body = target.add_node(target.root, node("Body"));
    let t_body_smr = smr(base_body_b, t_hips, &[t_hips], &[], &[77]);
    target.node_mut(t_body).components.push(t_body_smr);

    let _ = (junk_leaf, junk_prop, t_tail);
    Fixture {
        source,
        target,
        assets,
        fx,
        wave,
    }
}

#[test]
fn full_transfer_matches_the_spec() {
    let mut f = fixture();
    let report = transfer(&f.source, &mut f.target, &mut f.assets, &Options::default());
    let target = &f.target;
    let (_, idx) = target.path_map();
    let at = |p: &str| idx[p];

    // --- Report counts, hand-computed from the spec ---
    assert_eq!(report.transforms_copied, 20);
    assert_eq!(report.components_copied, 7);
    assert_eq!(report.components_removed, 0);
    assert_eq!(report.renderers_updated, 3);
    assert_eq!(report.blendshape_weights_copied, 2);
    assert_eq!(report.missing_removed, 0);
    assert_eq!(report.missing_counted, 0);
    assert_eq!(
        report.created_nodes,
        vec!["Armature".to_string(), "Hat".to_string()]
    );
    assert_eq!(report.deleted_nodes, vec!["JunkLeaf".to_string()]);
    let diagnosis = report
        .scale_diagnosis
        .expect("armature ratio 100 must be diagnosed");
    assert_eq!(diagnosis.source_scale_x, 1.0);
    assert_eq!(diagnosis.target_scale_x, 100.0);
    assert_eq!(diagnosis.ratio, 100.0);
    let mut produced = report.produced_assets.clone();
    produced.sort();
    assert_eq!(
        produced,
        vec![
            "Assets/AvatarDataTransfer/TargetAvatar/FX_ADT.controller".to_string(),
            "Assets/AvatarDataTransfer/TargetAvatar/wave_ADT.anim".to_string(),
        ]
    );

    // --- Structure: junk deleted, protected rig subtree untouched ---
    assert!(!target.is_live(1), "JunkLeaf must be deleted");
    assert!(target.is_live(idx["JunkProp"]));
    assert!(target.is_live(idx["JunkProp/ExtraBone"]));
    assert_eq!(
        target.node(idx["Rig"]).scale,
        [100.0, 100.0, 100.0],
        "unmatched Rig keeps its transform"
    );

    // --- Root transform: scale only ---
    let root = target.node(target.root);
    assert_eq!(root.scale, [2.0, 2.0, 2.0]);
    assert_eq!(root.position, [0.0, 0.0, 0.0]);

    // --- Matched transforms and active state ---
    assert_eq!(target.node(at("Rig/Hips")).position, [0.0, 1.0, 0.0]);
    assert_eq!(
        target.node(at("Rig/Hips/Spine/Chest/LeftArm")).position,
        [0.2, 0.1, 0.0]
    );
    assert!(
        !target.node(at("Rig/Hips/Tail")).active,
        "Tail takes the source's inactive state"
    );

    // --- Head: values copied, target bindings preserved, §7 overwrote
    // materials and (by name) blendshape weights ---
    let head = target.node(at("Rig/Hips/Spine/Chest/Neck/Head"));
    assert_eq!(
        head.components.len(),
        2,
        "MeshFilter must not be created on a pre-existing node"
    );
    let head_smr = &head.components[0];
    assert_eq!(head_smr.kind, CompKind::SkinnedMeshRenderer);
    assert_eq!(head_smr.get_field("quality"), Some(&FieldValue::Int(3)));
    assert_eq!(head_smr.materials, vec![11]);
    assert_eq!(
        head_smr.blend_weights,
        vec![20.0, 80.0],
        "Blink=20, Smile=80 in target mesh order"
    );
    assert!(
        head_smr.bones.contains(&idx["JunkProp/ExtraBone"]),
        "target keeps its own bone list"
    );
    assert_eq!(
        head.components[1].kind,
        CompKind::Generic("FaceDriver".to_string())
    );

    // --- Body: value copy with target mesh preserved, materials from §7 ---
    let body_smr = &target.node(at("Body")).components[0];
    assert_eq!(body_smr.get_field("bodyField"), Some(&FieldValue::Int(1)));
    assert_eq!(body_smr.materials, vec![13]);

    // --- Hat: created node, geometry created (external meshes), refs remapped ---
    let hat = target.node(at("Hat"));
    assert_eq!(hat.position, [0.0, 2.2, 0.0]);
    assert_eq!(hat.components.len(), 3);
    let prop = &hat.components[2];
    assert_eq!(
        prop.get_field("attach"),
        Some(&FieldValue::Ref(Ref::Node(at(
            "Rig/Hips/Spine/Chest/Neck/Head"
        ))))
    );
    assert_eq!(
        prop.get_field("face"),
        Some(&FieldValue::Ref(Ref::Component {
            node: at("Rig/Hips/Spine/Chest/Neck/Head"),
            index: 0
        }))
    );
    assert_eq!(
        prop.get_field("filter"),
        Some(&FieldValue::Ref(Ref::Component { node: 6, index: 1 })),
        "a kind absent on the target node leaves the reference unchanged (source ids)"
    );

    // --- Root animator: avatar asset preserved, controller adapted ---
    let root_animator = &target.node(target.root).components[0];
    assert_eq!(root_animator.avatar_asset, Some(9));
    assert_eq!(
        root_animator.get_field("speed"),
        Some(&FieldValue::Float(1.5))
    );
    let cloned_controller_id = root_animator.controller.expect("controller adapted");
    assert_ne!(cloned_controller_id, f.fx);
    let cloned = &f.assets.controllers[cloned_controller_id];
    assert_eq!(cloned.name, "FX_ADT");
    let sm = &cloned.layers[0].state_machine;
    let cloned_clip = match sm.states[0].motion {
        Motion::Clip(id) => id,
        _ => panic!("Wave state must hold the cloned clip"),
    };
    assert_ne!(cloned_clip, f.wave);
    assert_eq!(f.assets.clips[cloned_clip].name, "wave_ADT");
    let paths: Vec<&str> = f.assets.clips[cloned_clip]
        .bindings
        .iter()
        .map(|b| b.path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![
            "Rig/Hips/Spine/Chest/RightArm",
            "Rig/Hips",
            "Hat",
            "Armature/Ghost",
        ]
    );
    // Blend tree child and nested state machine share the one clone.
    match &sm.states[1].motion {
        Motion::BlendTree(children) => {
            assert_eq!(children[0], Motion::Clip(cloned_clip));
            assert_eq!(children[1], Motion::None);
        }
        _ => panic!("Idle state must stay a blend tree"),
    }
    assert_eq!(sm.children[0].states[0].motion, Motion::Clip(cloned_clip));
    // The original controller and clip are untouched.
    assert_eq!(f.assets.controllers[f.fx].name, "FX");
    assert_eq!(
        f.assets.clips[f.wave].bindings[0].path,
        "Armature/Hips/Spine/Chest/RightArm"
    );
}
