//! Host-neutral scene-graph model for avatar transfer.
//!
//! An avatar is a rooted tree of nodes. Each node carries a local
//! transform, an active flag, and components. The vocabulary mirrors the
//! surface the recovered specification manipulates (see `SPEC.md` in the
//! programme record), expressed over plain data so the core runs and is
//! tested without any engine.

use std::collections::HashMap;

pub type NodeId = usize;
pub type MeshId = usize;
pub type ControllerId = usize;
pub type ClipId = usize;

/// Where a mesh lives. The specification's geometry filter turns on
/// whether a mesh belongs to the source base's own asset, as opposed to
/// an external asset the avatar merely references.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshOrigin {
    /// The mesh is part of the base asset itself.
    SourceBase,
    /// The mesh lives in an external asset (opaque asset id).
    External(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub name: String,
    pub origin: MeshOrigin,
    /// Blendshape names in index order; weights on renderers align to this.
    pub blendshapes: Vec<String>,
}

impl Mesh {
    pub fn new(name: &str, origin: MeshOrigin, blendshapes: &[&str]) -> Self {
        Self {
            name: name.to_string(),
            origin,
            blendshapes: blendshapes.iter().map(|s| s.to_string()).collect(),
        }
    }

    pub fn blendshape_index(&self, name: &str) -> Option<usize> {
        self.blendshapes.iter().position(|n| n == name)
    }
}

/// Component kinds. Geometry kinds (renderer / mesh filter / mesh
/// collider) are the ones the specification's geometry rules govern.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompKind {
    SkinnedMeshRenderer,
    MeshRenderer,
    MeshFilter,
    MeshCollider,
    Animator,
    Generic(String),
}

impl CompKind {
    pub fn is_geometry(&self) -> bool {
        matches!(
            self,
            CompKind::SkinnedMeshRenderer
                | CompKind::MeshRenderer
                | CompKind::MeshFilter
                | CompKind::MeshCollider
        )
    }

    pub fn is_renderer(&self) -> bool {
        matches!(self, CompKind::SkinnedMeshRenderer | CompKind::MeshRenderer)
    }
}

/// A reference held by a component field (or a controller slot).
#[derive(Clone, Debug, PartialEq)]
pub enum Ref {
    /// A node in some avatar tree.
    Node(NodeId),
    /// A component, identified by its node and its index in that node's
    /// component list.
    Component { node: NodeId, index: usize },
    /// An animation controller.
    Controller(ControllerId),
    /// Any other asset (mesh, material, ...): never node-remapped.
    Asset(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Float(f32),
    Int(i64),
    Bool(bool),
    Text(String),
    Ref(Ref),
    RefList(Vec<Ref>),
}

/// One component on a node. Bindings (mesh, bones, materials, avatar
/// asset) are first-class because the specification's value copy
/// preserves them on the target while overwriting the plain fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub kind: CompKind,
    /// Broken (missing-script) component: invisible to component copy,
    /// handled only by the missing-component rules.
    pub missing: bool,
    pub mesh: Option<MeshId>,
    pub root_bone: Option<NodeId>,
    pub bones: Vec<NodeId>,
    /// Blendshape weights, aligned to the bound mesh's blendshape names.
    pub blend_weights: Vec<f32>,
    pub materials: Vec<u32>,
    /// Animator only: the rig asset the animator wears.
    pub avatar_asset: Option<u32>,
    /// Animator only: the animation controller in use.
    pub controller: Option<ControllerId>,
    /// Plain serialized values, including object references.
    pub fields: Vec<(String, FieldValue)>,
}

impl Component {
    pub fn new(kind: CompKind) -> Self {
        Self {
            kind,
            missing: false,
            mesh: None,
            root_bone: None,
            bones: Vec::new(),
            blend_weights: Vec::new(),
            materials: Vec::new(),
            avatar_asset: None,
            controller: None,
            fields: Vec::new(),
        }
    }

    pub fn generic(name: &str) -> Self {
        Self::new(CompKind::Generic(name.to_string()))
    }

    pub fn field(mut self, name: &str, value: FieldValue) -> Self {
        self.fields.push((name.to_string(), value));
        self
    }

    pub fn get_field(&self, name: &str) -> Option<&FieldValue> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub active: bool,
    pub components: Vec<Component>,
}

impl Node {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            parent: None,
            children: Vec::new(),
            position: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            active: true,
            components: Vec::new(),
        }
    }
}

/// One curve binding in an animation clip: a node path, a property, and
/// the curve payload (carried opaquely; remapping never touches data).
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub path: String,
    pub property: String,
    pub object_ref: bool,
    pub data: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    None,
    Clip(ClipId),
    BlendTree(Vec<Motion>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub name: String,
    pub motion: Motion,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StateMachine {
    pub states: Vec<State>,
    pub children: Vec<StateMachine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub state_machine: StateMachine,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Controller {
    pub name: String,
    /// False for runtime-only controllers with no backing asset; the
    /// specification returns those unchanged from adaptation.
    pub has_asset: bool,
    pub layers: Vec<Layer>,
    /// Override controllers: the base controller plus clip overrides
    /// (base clip, replacement clip).
    pub override_base: Option<ControllerId>,
    pub overrides: Vec<(ClipId, Option<ClipId>)>,
}

impl Controller {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            has_asset: true,
            layers: Vec::new(),
            override_base: None,
            overrides: Vec::new(),
        }
    }
}

/// The shared asset table: meshes, clips, and controllers are
/// project-level assets (as in the host the specification comes from),
/// referenced by id from every avatar. The transfer reads source
/// assets and appends adapted clones here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assets {
    pub meshes: Vec<Mesh>,
    pub clips: Vec<Clip>,
    pub controllers: Vec<Controller>,
}

impl Assets {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_mesh(&mut self, mesh: Mesh) -> MeshId {
        self.meshes.push(mesh);
        self.meshes.len() - 1
    }

    pub fn add_clip(&mut self, clip: Clip) -> ClipId {
        self.clips.push(clip);
        self.clips.len() - 1
    }

    pub fn add_controller(&mut self, controller: Controller) -> ControllerId {
        self.controllers.push(controller);
        self.controllers.len() - 1
    }
}

/// An avatar: a node arena (tombstoned on deletion) plus a root.
#[derive(Clone, Debug, PartialEq)]
pub struct Avatar {
    pub name: String,
    pub nodes: Vec<Option<Node>>,
    pub root: NodeId,
}

impl Avatar {
    pub fn new(name: &str, root_name: &str) -> Self {
        Self {
            name: name.to_string(),
            nodes: vec![Some(Node::new(root_name))],
            root: 0,
        }
    }

    pub fn node(&self, id: NodeId) -> &Node {
        self.nodes[id].as_ref().expect("live node")
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        self.nodes[id].as_mut().expect("live node")
    }

    pub fn is_live(&self, id: NodeId) -> bool {
        self.nodes.get(id).is_some_and(|n| n.is_some())
    }

    /// Append a child node under `parent`; returns its id.
    pub fn add_node(&mut self, parent: NodeId, mut node: Node) -> NodeId {
        node.parent = Some(parent);
        let id = self.nodes.len();
        self.nodes.push(Some(node));
        self.node_mut(parent).children.push(id);
        id
    }

    /// Tombstone a node and its whole subtree.
    pub fn delete_subtree(&mut self, id: NodeId) {
        let children = self.node(id).children.clone();
        for child in children {
            self.delete_subtree(child);
        }
        if let Some(parent) = self.node(id).parent {
            self.node_mut(parent).children.retain(|&c| c != id);
        }
        self.nodes[id] = None;
    }

    /// Path of a node: root is `""`, otherwise names joined with `/`.
    pub fn path_of(&self, mut id: NodeId) -> String {
        let mut parts: Vec<&str> = Vec::new();
        while id != self.root {
            parts.push(self.node(id).name.as_str());
            id = self.node(id).parent.expect("non-root node has a parent");
        }
        parts.reverse();
        parts.join("/")
    }

    /// Path map in depth-first order, plus a lookup index. On duplicate
    /// paths the later node wins the lookup, as in the specification's
    /// dictionary construction.
    pub fn path_map(&self) -> (Vec<(String, NodeId)>, HashMap<String, NodeId>) {
        let mut order: Vec<(String, NodeId)> = Vec::new();
        // Iterative DFS that visits children in order.
        let mut frames: Vec<(NodeId, String)> = vec![(self.root, String::new())];
        while let Some((id, path)) = frames.pop() {
            order.push((path.clone(), id));
            let children = &self.node(id).children;
            for child in children.iter().rev() {
                let child_path = if path.is_empty() {
                    self.node(*child).name.clone()
                } else {
                    format!("{path}/{}", self.node(*child).name)
                };
                frames.push((*child, child_path));
            }
        }
        let mut index: HashMap<String, NodeId> = HashMap::new();
        for (path, id) in &order {
            index.insert(path.clone(), *id);
        }
        (order, index)
    }

    /// First skinned-mesh renderer in depth-first order, with its node.
    pub fn first_skinned_renderer(&self) -> Option<(NodeId, &Component)> {
        let (order, _) = self.path_map();
        for (_, id) in order {
            for comp in &self.node(id).components {
                if comp.kind == CompKind::SkinnedMeshRenderer && !comp.missing {
                    return Some((id, comp));
                }
            }
        }
        None
    }
}
