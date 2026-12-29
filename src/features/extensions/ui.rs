//! Owned widget descriptions; no window IDs or rendering framework types.
use crate::domain::extension_ui::CursorStyle;
use std::{collections::BTreeMap, ops::Range, sync::Arc};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Block,
    Text,
    Icon,
    Button,
    Row,
    Column,
    TextInput,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Before,
    After,
    Append,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Attachment {
    // COMPAT(legacy-ui-mount): Preserve old root routing to statusbar.extensions.
    // New roots use Detached/Relative; owned descendants also carry this default.
    // Remove legacy root routing when legacy mount support ends, preserving descendant
    // handling. No removal version has been scheduled.
    #[default]
    Legacy,
    Detached,
    Relative {
        target: Arc<str>,
        relation: Relation,
        order: i32,
    },
    Shared {
        key: Arc<str>,
        contexts: Option<Vec<String>>,
        priority: i32,
        placement: Box<Attachment>,
    },
}
/// A color of the displayed theme, named by role. The renderer resolves it when it paints,
/// so a theme change needs no message to the extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Background,
    Panel,
    Surface,
    Foreground,
    MutedForeground,
    Border,
    Hover,
    Selection,
    SelectionForeground,
    Accent,
    AccentHover,
    OnAccent,
    Scrollbar,
    Warning,
    Error,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Rgb(u32),
    Role(Role),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Start,
    Center,
    End,
    Stretch,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    Start,
    Center,
    End,
    Between,
    Around,
    Evenly,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Mono,
    Sans,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSize {
    Small,
    Normal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Semibold,
    Bold,
}
/// What an extension set through `loog:ui/style`; every field unset is the default look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub grow: Option<f32>,
    pub shrink: Option<f32>,
    pub align_self: Option<Alignment>,
    pub align_items: Option<Alignment>,
    pub justify: Option<Spread>,
    pub wrap_children: Option<bool>,
    pub family: Option<Family>,
    pub size: Option<TextSize>,
    pub weight: Option<Weight>,
    pub wrap_text: Option<bool>,
    pub foreground: Option<Tint>,
    pub background: Option<Tint>,
}
/// An application control a node is drawn as, from `loog:ui/controls`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub role: ControlRole,
    pub enabled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ControlRole {
    Button(ButtonRole),
    Checkbox(CheckState),
    Switch(bool),
    Radio(bool),
    Badge,
    KeyCap,
    /// Done so far, from 0 to 1.
    Progress(f32),
    Spinner,
    Separator,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonRole {
    Primary,
    Destructive,
    Secondary,
    Compact,
    Quiet,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Off,
    On,
    Partial,
}
/// A windowed list: `count` rows of one height, of which the extension makes only the
/// nodes it is told are visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Windowed {
    pub count: u32,
    pub row_height: f32,
    pub selected: Option<u32>,
}
/// Pixels an extension drew, premultiplied BGRA. Frames are large, so two surfaces are
/// equal when they share the same frame, not when every byte matches.
#[derive(Clone, Debug)]
pub struct Surface {
    pub width: u32,
    pub height: u32,
    pub revision: u64,
    pub bgra: Option<Arc<[u8]>>,
}
impl PartialEq for Surface {
    fn eq(&self, other: &Self) -> bool {
        (self.width, self.height, self.revision) == (other.width, other.height, other.revision)
            && match (&self.bgra, &other.bgra) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
/// What `loog:ui/rows` set on a node: it is a list, or it is one row of a parent list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub windowed: Option<Windowed>,
    pub row: Option<u32>,
    /// The height of the content, when the node is a scroll area.
    pub scroll: Option<f32>,
    /// The pixel surface, when the node is a canvas.
    pub canvas: Option<Surface>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Properties {
    pub id: Arc<str>,
    pub kind: Kind,
    pub text: Option<String>,
    pub icon: Option<Arc<str>>,
    pub foreground: Option<u32>,
    pub background: Option<u32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub padding: f32,
    pub gap: f32,
    pub visible: bool,
    pub label: Option<String>,
    pub cursor: Option<CursorStyle>,
    pub style: Style,
    pub control: Option<Control>,
    pub component: Option<std::sync::Arc<loog_extension_host::components::Component>>,
    pub list: Listing,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn node(id: u64, parent: Option<u64>, visible: bool) -> FlatNode {
        FlatNode {
            node: id,
            parent,
            attachment: Attachment::Legacy,
            properties: Properties {
                id: format!("n{id}").into(),
                kind: Kind::Block,
                text: None,
                icon: None,
                foreground: None,
                background: None,
                width: None,
                height: None,
                padding: 0.0,
                gap: 0.0,
                visible,
                label: None,
                control: None,
                component: None,
                cursor: None,
                style: Style::default(),
                list: Listing::default(),
            },
            motion: Default::default(),
        }
    }
    #[test]
    fn unchanged_subtrees_are_shared_and_visibility_follows_ancestors() {
        let mut model = Model::default();
        model.begin_session(1);
        model.replace(
            1,
            "a".into(),
            1,
            vec![
                node(1, None, true),
                node(2, Some(1), true),
                node(3, None, true),
            ],
        );
        let stable = model.roots()[1].clone();
        let events = model.replace(
            1,
            "a".into(),
            1,
            vec![
                node(1, None, false),
                node(2, Some(1), true),
                node(3, None, true),
            ],
        );
        assert!(Arc::ptr_eq(&stable, &model.roots()[1]));
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .all(|(_, payload)| *payload == Payload::Visibility(false))
        );
        assert!(model.owns(&stable.origin));
        model.begin_session(2);
        assert!(!model.owns(&stable.origin));
        model.replace(2, "a".into(), 1, vec![node(1, None, true)]);
        model.remove(1, "a");
        assert_eq!(model.roots().len(), 1);
        model.replace(1, "a".into(), 1, vec![]);
        assert_eq!(model.roots().len(), 1);
        model.end_session(2);
        model.replace(2, "a".into(), 1, vec![node(1, None, true)]);
        assert!(
            model.roots().is_empty(),
            "late snapshots cannot revive an unloaded host"
        );
    }
    #[test]
    fn public_ids_cannot_collide_across_ambiguous_owner_names() {
        let first = Origin {
            owner: "a".into(),
            session: 1,
            generation: 2,
            node: 1,
            id: "1.2.n1".into(),
        };
        let second = Origin {
            owner: "a.1.2".into(),
            session: 1,
            generation: 2,
            node: 1,
            id: "n1".into(),
        };
        assert_ne!(first.public_id(), second.public_id());
    }

    fn candidate(context: &str, priority: i32) -> FlatNode {
        let mut value = node(1, None, true);
        value.attachment = Attachment::Shared {
            key: "example.shared-region.v1".into(),
            contexts: Some(vec![context.into()]),
            priority,
            placement: Box::new(Attachment::Relative {
                target: "native.anchor".into(),
                relation: Relation::Before,
                order: 10,
            }),
        };
        value
    }
    #[test]
    fn shared_regions_select_one_context_match_and_survive_creator_removal() {
        let mut model = Model::default();
        model.begin_session(1);
        model.replace(1, "b".into(), 1, vec![candidate("file-a", 1)]);
        model.replace(1, "a".into(), 1, vec![candidate("file-a", 1)]);
        model.replace(1, "c".into(), 1, vec![candidate("file-b", 99)]);
        assert!(
            model.roots().is_empty(),
            "scoped entries do not leak into other contexts"
        );
        let roots = model.roots_for(Some("file-a"));
        assert_eq!(roots.len(), 1);
        assert_eq!(
            roots[0].origin.owner.as_ref(),
            "a",
            "ties do not depend on arrival order"
        );
        assert_eq!(
            model.roots_for(Some("file-b"))[0].origin.owner.as_ref(),
            "c"
        );
        let old = roots[0].origin.clone();
        model.remove(1, "a");
        assert!(!model.owns(&old));
        assert_eq!(
            model.roots_for(Some("file-a"))[0].origin.owner.as_ref(),
            "b"
        );
        model.replace(1, "b".into(), 2, vec![candidate("file-a", 2)]);
        model.replace(1, "b".into(), 1, vec![candidate("file-a", 99)]);
        assert_eq!(model.roots_for(Some("file-a"))[0].origin.generation, 2);
        model.remove(1, "b");
        assert!(model.roots_for(Some("file-a")).is_empty());
        model.end_session(1);
        assert!(model.roots_for(Some("file-b")).is_empty());
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub owner: Arc<str>,
    pub session: u64,
    pub generation: u64,
    pub node: u64,
    pub id: Arc<str>,
}
impl Origin {
    pub fn public_id(&self) -> Arc<str> {
        format!(
            "ext.{}:{}.{}.{}.{}",
            self.owner.len(),
            self.owner,
            self.session,
            self.generation,
            self.id
        )
        .into()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerPhase {
    Down,
    Move,
    Up,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKey {
    Primary,
    Secondary,
    Middle,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Click,
    Input(String),
    Selection(Range<usize>),
    Visibility(bool),
    Focus(bool),
    /// Rows `first..last` of a list are visible.
    Range(u32, u32),
    /// The person selected a row of a list.
    Selected(u32),
    /// The person activated a row of a list.
    Activated(u32),
    /// The pointer did something over a canvas, in pixels of its surface.
    Pointer {
        x: f32,
        y: f32,
        phase: PointerPhase,
        button: Option<PointerKey>,
    },
    /// The wheel turned over a canvas, in pixels.
    Wheel(f32, f32),
    /// The person did something with a component: what, and to which part (JSON).
    Component { action: &'static str, value: String },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub origin: Origin,
    pub attachment: Attachment,
    pub properties: Properties,
    pub motion: super::motion::Motion,
    pub children: Vec<Arc<Node>>,
}
pub struct FlatNode {
    pub node: u64,
    pub parent: Option<u64>,
    pub attachment: Attachment,
    pub properties: Properties,
    pub motion: super::motion::Motion,
}
#[derive(Clone, Default)]
struct Owner {
    generation: u64,
    roots: Vec<Arc<Node>>,
    nodes: BTreeMap<u64, Arc<Node>>,
    visible: BTreeMap<u64, bool>,
}
#[derive(Clone, Default)]
pub struct Model {
    session: u64,
    active: bool,
    owners: BTreeMap<Arc<str>, Owner>,
}
impl Model {
    pub fn roots(&self) -> Vec<Arc<Node>> {
        self.roots_for(None)
    }
    /// Materialize one candidate per opaque shared key for the current context.
    /// All content, eligibility and priority values come from extensions.
    pub fn roots_for(&self, context: Option<&str>) -> Vec<Arc<Node>> {
        let mut roots = Vec::new();
        let mut shared = BTreeMap::<Arc<str>, (i32, Arc<Node>)>::new();
        for root in self.owners.values().flat_map(|owner| &owner.roots) {
            let Attachment::Shared {
                key,
                contexts,
                priority,
                ..
            } = &root.attachment
            else {
                roots.push(root.clone());
                continue;
            };
            if !root.properties.visible
                || contexts.as_ref().is_some_and(|values| {
                    !context.is_some_and(|context| values.iter().any(|value| value == context))
                })
            {
                continue;
            }
            let replace = shared.get(key).is_none_or(|(old_priority, old)| {
                priority > old_priority
                    || (priority == old_priority
                        && (&root.origin.owner, &root.origin.id)
                            < (&old.origin.owner, &old.origin.id))
            });
            if replace {
                shared.insert(key.clone(), (*priority, root.clone()));
            }
        }
        roots.extend(shared.into_values().map(|(_, root)| root));
        roots
    }
    pub fn owns(&self, origin: &Origin) -> bool {
        self.owners.get(&origin.owner).is_some_and(|owner| {
            owner.generation == origin.generation
                && owner
                    .nodes
                    .get(&origin.node)
                    .is_some_and(|node| node.origin == *origin)
        })
    }
    pub fn begin_session(&mut self, session: u64) {
        if session > self.session {
            self.session = session;
            self.active = true;
            self.owners.clear();
        }
    }
    pub fn end_session(&mut self, session: u64) {
        if self.session == session {
            self.active = false;
            self.owners.clear();
        }
    }
    pub fn remove(&mut self, session: u64, owner: &str) {
        if self.session == session {
            self.owners.remove(owner);
        }
    }
    pub fn replace(
        &mut self,
        session: u64,
        owner: Arc<str>,
        generation: u64,
        nodes: Vec<FlatNode>,
    ) -> Vec<(Origin, Payload)> {
        if !self.active || session != self.session {
            return vec![];
        }
        if self
            .owners
            .get(&owner)
            .is_some_and(|entry| entry.generation > generation)
        {
            return vec![];
        }
        let previous = self
            .owners
            .remove(&owner)
            .filter(|entry| entry.generation == generation)
            .unwrap_or_default();
        let mut next = Owner {
            generation,
            ..Default::default()
        };
        /// What every node of one report is built against.
        struct Build<'a> {
            flat: &'a [FlatNode],
            owner: &'a Arc<str>,
            session: u64,
            generation: u64,
            previous: &'a Owner,
        }
        fn build(
            node: &FlatNode,
            shared: &Build<'_>,
            next: &mut Owner,
            parent_visible: bool,
        ) -> Arc<Node> {
            let Build {
                flat,
                owner,
                session,
                generation,
                previous,
            } = *shared;
            let origin = Origin {
                owner: owner.clone(),
                session,
                generation,
                node: node.node,
                id: node.properties.id.clone(),
            };
            let visible = parent_visible && node.properties.visible;
            let children = flat
                .iter()
                .filter(|child| child.parent == Some(node.node))
                .map(|child| build(child, shared, next, visible))
                .collect();
            let model = Node {
                origin,
                attachment: node.attachment.clone(),
                properties: node.properties.clone(),
                motion: node.motion.clone(),
                children,
            };
            let shared = previous
                .nodes
                .get(&node.node)
                .filter(|old| old.as_ref() == &model)
                .cloned()
                .unwrap_or_else(|| Arc::new(model));
            next.nodes.insert(node.node, shared.clone());
            next.visible.insert(node.node, visible);
            shared
        }
        let shared = Build {
            flat: &nodes,
            owner: &owner,
            session,
            generation,
            previous: &previous,
        };
        for root in nodes.iter().filter(|node| node.parent.is_none()) {
            let root = build(root, &shared, &mut next, true);
            next.roots.push(root);
        }
        let mut events = vec![];
        for (id, node) in &next.nodes {
            let visible = next.visible[id];
            if previous.visible.get(id).copied() != Some(visible) {
                events.push((node.origin.clone(), Payload::Visibility(visible)));
            }
        }
        for (id, node) in &previous.nodes {
            if !next.nodes.contains_key(id) {
                events.push((node.origin.clone(), Payload::Visibility(false)));
            }
        }
        self.owners.insert(owner, next);
        events
    }
}
