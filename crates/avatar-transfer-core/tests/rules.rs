//! Focused tests for the rules most likely to be implemented wrong:
//! the §6 geometry-creation matrix, §6b's geometry exemption, the §5
//! missing-component modes, and §9's no-op condition.

use avatar_transfer_core::*;

fn smr(mesh: usize) -> Component {
    let mut c = Component::new(CompKind::SkinnedMeshRenderer);
    c.mesh = Some(mesh);
    c
}

fn filter(mesh: usize) -> Component {
    let mut c = Component::new(CompKind::MeshFilter);
    c.mesh = Some(mesh);
    c
}

fn kinds(avatar: &Avatar, node: usize) -> Vec<CompKind> {
    avatar
        .node(node)
        .components
        .iter()
        .map(|c| c.kind.clone())
        .collect()
}

/// Source: root + child "N" with `source_comps`. Target: root, plus
/// child "N" with `target_comps` when `target_has_node` is true.
fn run_pair(
    assets: &mut Assets,
    source_comps: Vec<Component>,
    target_comps: Vec<Component>,
    target_has_node: bool,
    options: &Options,
) -> (Avatar, TransferReport) {
    let mut source = Avatar::new("S", "S");
    let s_n = source.add_node(source.root, Node::new("N"));
    source.node_mut(s_n).components = source_comps;
    let mut target = Avatar::new("T", "T");
    if target_has_node {
        let t_n = target.add_node(target.root, Node::new("N"));
        target.node_mut(t_n).components = target_comps;
    }
    let report = transfer(&source, &mut target, assets, options);
    (target, report)
}

fn child_n(avatar: &Avatar) -> usize {
    let (_, idx) = avatar.path_map();
    idx["N"]
}

#[test]
fn geometry_creation_matrix() {
    let mut assets = Assets::new();
    let external = assets.add_mesh(Mesh::new("Ext", MeshOrigin::External(1), &[]));
    let from_base = assets.add_mesh(Mesh::new("Base", MeshOrigin::SourceBase, &[]));
    let opts = Options::default();

    // (a) pre-existing node, external mesh: geometry is never created.
    let (t, _) = run_pair(&mut assets, vec![smr(external)], vec![], true, &opts);
    assert_eq!(kinds(&t, child_n(&t)), vec![]);

    // (b) pre-existing node, mesh from the source base: still never.
    let (t, _) = run_pair(&mut assets, vec![smr(from_base)], vec![], true, &opts);
    assert_eq!(kinds(&t, child_n(&t)), vec![]);

    // (c) created node, no base-mesh geometry on the source node:
    // geometry IS created.
    let (t, _) = run_pair(&mut assets, vec![filter(external)], vec![], false, &opts);
    assert_eq!(kinds(&t, child_n(&t)), vec![CompKind::MeshFilter]);

    // (d) created node where one geometry component references the
    // source base's mesh: src_geo is a per-node flag, so BOTH geometry
    // components are suppressed — but a non-geometry component on the
    // same node is still created.
    let (t, _) = run_pair(
        &mut assets,
        vec![
            smr(from_base),
            filter(external),
            Component::generic("Driver"),
        ],
        vec![],
        false,
        &opts,
    );
    assert_eq!(
        kinds(&t, child_n(&t)),
        vec![CompKind::Generic("Driver".to_string())]
    );
}

#[test]
fn remove_extra_components_spares_geometry() {
    let mut assets = Assets::new();
    let external = assets.add_mesh(Mesh::new("Ext", MeshOrigin::External(1), &[]));
    let mut a_src = Component::generic("A");
    a_src.fields.push(("f".into(), FieldValue::Int(1)));
    let mut a_extra = Component::generic("A");
    a_extra.fields.push(("f".into(), FieldValue::Int(9)));
    let options = Options {
        remove_extra_components: true,
        ..Options::default()
    };
    let (t, report) = run_pair(
        &mut assets,
        vec![a_src, smr(external)],
        vec![
            Component::generic("A"),
            a_extra,
            smr(external),
            smr(external),
        ],
        true,
        &options,
    );
    let n = child_n(&t);
    let comps = &t.node(n).components;
    let generics: Vec<_> = comps
        .iter()
        .filter(|c| c.kind == CompKind::Generic("A".to_string()))
        .collect();
    assert_eq!(generics.len(), 1, "the extra value component is trimmed");
    assert_eq!(
        generics[0].get_field("f"),
        Some(&FieldValue::Int(1)),
        "the paired one survives, value-copied"
    );
    let renderers = comps
        .iter()
        .filter(|c| c.kind == CompKind::SkinnedMeshRenderer)
        .count();
    assert_eq!(renderers, 2, "extra geometry components are exempt");
    assert_eq!(report.components_removed, 1);
}

#[test]
fn missing_component_modes() {
    let assets = &mut Assets::new();
    let build = |assets: &mut Assets, options: &Options| {
        let mut missing = Component::generic("LostScript");
        missing.missing = true;
        let mut normal = Component::generic("Driver");
        normal.fields.push(("v".into(), FieldValue::Int(2)));
        let mut src_normal = Component::generic("Driver");
        src_normal.fields.push(("v".into(), FieldValue::Int(5)));
        let mut source = Avatar::new("S", "S");
        let s_n = source.add_node(source.root, Node::new("N"));
        source.node_mut(s_n).components = vec![src_normal];
        let mut target = Avatar::new("T", "T");
        let t_n = target.add_node(target.root, Node::new("N"));
        target.node_mut(t_n).components = vec![missing, normal];
        let report = transfer(&source, &mut target, assets, options);
        (target, report, t_n)
    };

    // Safe mode off (the default): the missing component is removed
    // before copying and counted as removed.
    let (t, report, n) = build(assets, &Options::default());
    assert_eq!(report.missing_removed, 1);
    assert_eq!(report.missing_counted, 0);
    assert_eq!(t.node(n).components.len(), 1);
    assert_eq!(
        t.node(n).components[0].get_field("v"),
        Some(&FieldValue::Int(5))
    );

    // Safe mode on: it stays, and is counted at the end.
    let options = Options {
        copy_missing_components: true,
        ..Options::default()
    };
    let (t, report, n) = build(assets, &options);
    assert_eq!(report.missing_removed, 0);
    assert_eq!(report.missing_counted, 1);
    assert_eq!(t.node(n).components.len(), 2);
    assert!(t.node(n).components[0].missing);
}

#[test]
fn controller_untouched_when_no_path_changes() {
    let mut assets = Assets::new();
    let clip = assets.add_clip(Clip {
        name: "c".into(),
        bindings: vec![Binding {
            path: "Arm".into(),
            property: "x".into(),
            object_ref: false,
            data: vec![],
        }],
    });
    let mut ctrl = Controller::new("C");
    ctrl.layers.push(Layer {
        state_machine: StateMachine {
            states: vec![State {
                name: "S".into(),
                motion: Motion::Clip(clip),
            }],
            children: vec![],
        },
    });
    let ctrl = assets.add_controller(ctrl);

    let build = |controller: Option<usize>| {
        let mut a = Avatar::new("A", "A");
        let arm = a.add_node(a.root, Node::new("Arm"));
        let mut animator = Component::new(CompKind::Animator);
        animator.controller = controller;
        a.node_mut(arm).components.push(animator);
        a
    };
    let source = build(Some(ctrl));
    let mut target = build(None);
    let report = transfer(&source, &mut target, &mut assets, &Options::default());

    assert!(
        report.produced_assets.is_empty(),
        "identical paths mean no adaptation"
    );
    assert_eq!(assets.controllers.len(), 1, "no clone was produced");
    let (_, idx) = target.path_map();
    let animator = &target.node(idx["Arm"]).components[0];
    assert_eq!(
        animator.controller,
        Some(ctrl),
        "the shared asset reference passes through"
    );
}
