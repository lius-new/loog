use super::*;

/// Most rows one windowed list may stand for.
const MAX_ROWS: u32 = 1_000_000;
/// Tallest scroll content, in logical pixels.
const MAX_CONTENT_HEIGHT: f32 = 1_000_000.0;
/// Longest edge of a canvas, in pixels.
const MAX_CANVAS_EDGE: u32 = 2048;
/// Most frame bytes one extension keeps across its canvases.
const MAX_CANVAS_BYTES: usize = 32 * 1024 * 1024;
/// The most that all of one extension's components may be described by.
const MAX_COMPONENT_BYTES: usize = 1024 * 1024;

/// What an extension asked the host to do with one node's look while it is composited.
/// `revision` changes with every request, so a consumer can tell something is new.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct UiMotion {
    pub revision: u64,
    /// Native monotonic start time; not part of the guest ABI or serialized data.
    #[serde(skip)]
    pub started_at: Option<std::time::Instant>,
    pub resting: Vec<(MotionProperty, f32)>,
    pub smoothing: Vec<MotionSmoothing>,
    /// The revision it was started at, and the animation itself.
    pub animation: Option<(u64, MotionAnimation)>,
}

const MAX_ANIMATED_NODES: usize = 16;
const MAX_KEYFRAMES: usize = 16;
const MAX_MOTION_MS: u32 = 3_600_000;

fn motion_error(message: &str) -> HostError {
    host_error(ErrorKind::InvalidEdit, message)
}

fn value_allowed(property: MotionProperty, value: f32) -> bool {
    value.is_finite()
        && match property {
            MotionProperty::Rotation => value.abs() <= 36_000.0,
            MotionProperty::ScaleX | MotionProperty::ScaleY => (0.0..=64.0).contains(&value),
            MotionProperty::TranslateX | MotionProperty::TranslateY => value.abs() <= 10_000.0,
            MotionProperty::Opacity => (0.0..=1.0).contains(&value),
        }
}

fn easing_allowed(easing: &MotionEasing) -> bool {
    match easing {
        MotionEasing::Linear => true,
        MotionEasing::CubicBezier((x1, y1, x2, y2)) => {
            (0.0..=1.0).contains(x1)
                && (0.0..=1.0).contains(x2)
                && y1.is_finite()
                && y2.is_finite()
                && y1.abs() <= 4.0
                && y2.abs() <= 4.0
        }
    }
}

fn check_animation(animation: &MotionAnimation) -> Result<(), HostError> {
    if animation.tracks.is_empty() || animation.tracks.len() > 6 {
        return Err(motion_error("an animation needs one to six tracks"));
    }
    if animation.duration_ms == 0
        || animation.duration_ms > MAX_MOTION_MS
        || animation.delay_ms > MAX_MOTION_MS
        || animation
            .iterations
            .is_some_and(|count| count == 0 || count > 1_000_000)
    {
        return Err(host_error(
            ErrorKind::LimitExceeded,
            "animation timing exceeds its budget",
        ));
    }
    for (index, track) in animation.tracks.iter().enumerate() {
        if animation.tracks[..index]
            .iter()
            .any(|other| other.property == track.property)
        {
            return Err(motion_error("an animation has one track per property"));
        }
        let keys = &track.keyframes;
        if keys.len() < 2 || keys.len() > MAX_KEYFRAMES {
            return Err(motion_error("a track needs two to sixteen keyframes"));
        }
        if keys.first().map(|key| key.offset) != Some(0.0)
            || keys.last().map(|key| key.offset) != Some(1.0)
            // Offsets must not decrease; NaN has no order, so it is rejected too.
            || keys.windows(2).any(|pair| {
                !matches!(
                    pair[0].offset.partial_cmp(&pair[1].offset),
                    Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
                )
            })
            || keys
                .iter()
                .any(|key| !value_allowed(track.property, key.value))
        {
            return Err(motion_error(
                "keyframes must run from offset 0 to 1 in order, with values in range",
            ));
        }
        if !easing_allowed(&track.easing) {
            return Err(motion_error("invalid easing curve"));
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Tree {
    next: u64,
    nodes: BTreeMap<u64, UiNode>,
    sequence: Vec<u64>,
    sibling_orders: BTreeMap<u64, (u64, u8, i32)>,
    dirty: bool,
    operations: usize,
}
impl Tree {
    pub fn begin_round(&mut self) {
        self.operations = 0;
    }
    fn budget(&mut self) -> Result<(), HostError> {
        if self.operations >= 64 {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "UI operation budget exceeded for this round",
            ));
        }
        self.operations += 1;
        Ok(())
    }
    fn validate(
        &self,
        description: &UiDescription,
        replacing: Option<u64>,
    ) -> Result<(), HostError> {
        let bytes = |d: &UiDescription| {
            d.id.len()
                + d.text.as_ref().map_or(0, String::len)
                + d.icon.as_ref().map_or(0, String::len)
                + d.label.as_ref().map_or(0, String::len)
        };
        if description.id.is_empty()
            || description.id.len() > 128
            || description.id.contains('\0')
            || description.text.as_ref().is_some_and(|s| s.len() > 4096)
            || description.icon.as_ref().is_some_and(|s| s.len() > 256)
            || description.label.as_ref().is_some_and(|s| s.len() > 4096)
        {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "UI identifiers or text exceed their budget",
            ));
        }
        if [description.width, description.height]
            .into_iter()
            .flatten()
            .any(|n| !n.is_finite() || !(0.0..=4096.0).contains(&n))
            || [description.padding, description.gap]
                .into_iter()
                .any(|n| !n.is_finite() || !(0.0..=128.0).contains(&n))
        {
            return Err(host_error(ErrorKind::InvalidEdit, "invalid UI dimensions"));
        }
        if self
            .nodes
            .iter()
            .any(|(id, node)| Some(*id) != replacing && node.description.id == description.id)
        {
            return Err(host_error(ErrorKind::Conflict, "duplicate UI identifier"));
        }
        let total: usize = self
            .nodes
            .iter()
            .filter(|(id, _)| Some(**id) != replacing)
            .map(|(_, n)| bytes(&n.description))
            .sum();
        if total + bytes(description) > 64 * 1024 {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "UI text budget exceeded",
            ));
        }
        Ok(())
    }
    pub fn create(
        &mut self,
        parent: UiParent,
        description: UiDescription,
    ) -> Result<u64, HostError> {
        self.budget()?;
        self.validate(&description, None)?;
        if self.nodes.len() >= 256 {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "UI node budget exceeded",
            ));
        }
        let mut ancestor = &parent;
        let mut depth = 1;
        loop {
            match ancestor {
                // COMPAT(legacy-ui-mount): Accept the old statusbar mount for existing components.
                // New roots use ui.detached plus loog:ui/tree relative placement.
                // Remove only the statusbar alternative when legacy mount support ends;
                // no removal version has been scheduled. ui.detached remains required.
                UiParent::Mount(name)
                    if name == "statusbar.extensions" || name == "ui.detached" =>
                {
                    break;
                }
                UiParent::Mount(_) => {
                    return Err(host_error(
                        ErrorKind::PermissionDenied,
                        "that host node is not an extension mount",
                    ));
                }
                UiParent::Node(id) => {
                    let node = self.nodes.get(id).ok_or_else(|| {
                        host_error(
                            ErrorKind::ExpiredHandle,
                            "UI parent does not belong to this instance",
                        )
                    })?;
                    if !matches!(
                        node.description.kind,
                        UiKind::Block | UiKind::Row | UiKind::Column | UiKind::Button
                    ) {
                        return Err(host_error(
                            ErrorKind::InvalidEdit,
                            "this widget cannot contain children",
                        ));
                    }
                    ancestor = &node.parent;
                    depth += 1;
                    if depth > 16 {
                        return Err(host_error(
                            ErrorKind::LimitExceeded,
                            "UI depth budget exceeded",
                        ));
                    }
                }
            }
        }
        self.next += 1;
        let node = self.next;
        self.nodes.insert(
            node,
            UiNode {
                node,
                parent,
                description,
                placement: None,
                motion: UiMotion::default(),
                shared: None,
                cursor: None,
                style: None,
                control: None,
                component: None,
                component_bytes: 0,
                rows: None,
                row: None,
                scroll: None,
                canvas: None,
            },
        );
        self.sequence.push(node);
        self.dirty = true;
        Ok(node)
    }
    /// Publish only an owned root; shared keys never grant cross-instance mutation.
    pub fn publish_shared(
        &mut self,
        node: u64,
        mut contribution: UiContribution,
    ) -> Result<(), HostError> {
        self.budget()?;
        if contribution.key.is_empty()
            || contribution.key.len() > 128
            || contribution.key.contains('\0')
        {
            return Err(host_error(ErrorKind::InvalidEdit, "invalid shared UI key"));
        }
        if let Some(contexts) = &mut contribution.contexts {
            if contexts.len() > 256
                || contexts
                    .iter()
                    .any(|value| value.is_empty() || value.len() > 4096 || value.contains('\0'))
                || contexts.iter().map(String::len).sum::<usize>() > 32768
            {
                return Err(host_error(
                    ErrorKind::LimitExceeded,
                    "shared UI contexts exceed their budget",
                ));
            }
            contexts.sort();
            contexts.dedup();
        }
        let root = self.nodes.get_mut(&node).ok_or_else(|| {
            host_error(
                ErrorKind::ExpiredHandle,
                "UI node does not belong to this instance",
            )
        })?;
        if !matches!(&root.parent, UiParent::Mount(name) if name == "ui.detached")
            || !matches!(
                &root.placement,
                Some(UiPlacement {
                    target: UiTarget::PublicId(_),
                    ..
                })
            )
        {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "shared UI requires a root placed against a public target",
            ));
        }
        root.shared = Some(contribution);
        self.dirty = true;
        Ok(())
    }

    /// Count one operation and find the node a motion request is about.
    fn owned_node_mut(&mut self, node: u64) -> Result<&mut UiNode, HostError> {
        self.budget()?;
        self.nodes.get_mut(&node).ok_or_else(|| {
            host_error(
                ErrorKind::ExpiredHandle,
                "UI node does not belong to this instance",
            )
        })
    }
    pub fn set_cursor(&mut self, node: u64, cursor: Option<UiCursor>) -> Result<(), HostError> {
        let target = self.owned_node_mut(node)?;
        if target.cursor != cursor {
            target.cursor = cursor;
            self.dirty = true;
        }
        Ok(())
    }

    /// Draw an owned node as an application control, or with `None` as itself.
    pub fn set_control(&mut self, node: u64, control: Option<UiControl>) -> Result<(), HostError> {
        let target = self.owned_node_mut(node)?;
        if let Some(UiControl {
            role: ControlRole::Progress(done),
            ..
        }) = &control
            && !(done.is_finite() && (0.0..=1.0).contains(done))
        {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "progress must be between 0 and 1",
            ));
        }
        // The generated record has no equality; its serialized form is the value.
        let same = |a: &Option<UiControl>, b: &Option<UiControl>| {
            serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
        };
        if !same(&target.control, &control) {
            target.control = control;
            self.dirty = true;
        }
        Ok(())
    }

    /// Draw an owned node as the component `name` told `props`, or with `None` as
    /// itself.
    pub fn set_component(&mut self, node: u64, component: Option<(&str, &str)>) -> Result<(), HostError> {
        let (parsed, bytes) = match component {
            Some((name, props)) => {
                let parsed = crate::components::Component::parse(name, props)
                    .map_err(|error| host_error(ErrorKind::InvalidEdit, &error))?;
                (Some(Arc::new(parsed)), props.len())
            }
            None => (None, 0),
        };
        self.owned_node_mut(node)?;
        let others: usize = self.nodes.iter().filter(|(id, _)| **id != node).map(|(_, n)| n.component_bytes).sum();
        if others + bytes > MAX_COMPONENT_BYTES {
            return Err(host_error(ErrorKind::LimitExceeded, "too much is described by components"));
        }
        let target = self.owned_node_mut(node)?;
        target.component_bytes = bytes;
        if target.component != parsed {
            target.component = parsed;
            self.dirty = true;
        }
        Ok(())
    }

    /// Replace the whole style of an owned node; `None` restores the defaults. Numbers
    /// must be finite and within the same bounds as the description's sizes.
    pub fn set_style(&mut self, node: u64, style: Option<UiStyle>) -> Result<(), HostError> {
        let target = self.owned_node_mut(node)?;
        if let Some(style) = &style {
            let share = |value: Option<f32>| {
                value.is_none_or(|n| n.is_finite() && (0.0..=64.0).contains(&n))
            };
            if !share(style.layout.grow) || !share(style.layout.shrink) {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "grow and shrink must be between 0 and 64",
                ));
            }
            let rgb = |color: &Option<StyleColor>| !matches!(color, Some(StyleColor::Rgb(value)) if *value > 0xFF_FFFF);
            if !rgb(&style.colors.foreground) || !rgb(&style.colors.background) {
                return Err(host_error(ErrorKind::InvalidEdit, "invalid UI color"));
            }
        }
        // The generated record has no equality; its serialized form is the value.
        let same = |a: &Option<UiStyle>, b: &Option<UiStyle>| {
            serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
        };
        if !same(&target.style, &style) {
            target.style = style;
            self.dirty = true;
        }
        Ok(())
    }

    /// Turn an owned node into a windowed list, or with `None` back into a plain node.
    /// The list is not measured from its parent, so it needs an explicit size; a plain
    /// container with children cannot silently become one that draws nothing.
    pub fn set_rows(&mut self, node: u64, rows: Option<UiRows>) -> Result<(), HostError> {
        let target = self.owned_node_mut(node)?;
        if let Some(rows) = &rows {
            if rows.count > MAX_ROWS || !(8.0..=256.0).contains(&rows.row_height) {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "a list has at most 1,000,000 rows of 8 to 256 pixels",
                ));
            }
            if rows.selected.is_some_and(|index| index >= rows.count) {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "the selected row is outside the list",
                ));
            }
            let sized = |size: Option<f32>| size.is_some_and(|size| size > 0.0);
            if !sized(target.description.width) || !sized(target.description.height) {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "a list needs an explicit width and height",
                ));
            }
        }
        let same = target
            .rows
            .as_ref()
            .map(|r| (r.count, r.row_height.to_bits(), r.selected))
            == rows
                .as_ref()
                .map(|r| (r.count, r.row_height.to_bits(), r.selected));
        if !same {
            target.rows = rows;
            self.dirty = true;
        }
        Ok(())
    }

    /// Turn an owned node into a canvas, or with `None` back into a plain node. Changing
    /// the size drops the frame, which was drawn for another size.
    pub fn set_canvas(
        &mut self,
        node: u64,
        spec: Option<bindings::loog::ui::canvas::Spec>,
    ) -> Result<(), HostError> {
        let target = self.owned_node_mut(node)?;
        let Some(spec) = spec else {
            if target.canvas.take().is_some() {
                self.dirty = true;
            }
            return Ok(());
        };
        let edge = |value: u32| (1..=MAX_CANVAS_EDGE).contains(&value);
        if !edge(spec.width) || !edge(spec.height) {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "a canvas is 1 to 2048 pixels on each side",
            ));
        }
        let sized = |size: Option<f32>| size.is_some_and(|size| size > 0.0);
        if !sized(target.description.width) || !sized(target.description.height) {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "a canvas needs an explicit width and height",
            ));
        }
        if target
            .canvas
            .as_ref()
            .is_none_or(|known| (known.width, known.height) != (spec.width, spec.height))
        {
            target.canvas = Some(UiCanvas {
                width: spec.width,
                height: spec.height,
                revision: target.canvas.as_ref().map_or(0, |known| known.revision),
                frame: None,
            });
            self.dirty = true;
        }
        Ok(())
    }

    /// Replace the frame of a canvas. The bytes are exactly its size in premultiplied BGRA,
    /// and the frames of all the extension's canvases stay within one budget.
    pub fn present(&mut self, node: u64, bgra: Vec<u8>) -> Result<(), HostError> {
        self.budget()?;
        let others: usize = self
            .nodes
            .values()
            .filter(|other| other.node != node)
            .filter_map(|other| {
                other
                    .canvas
                    .as_ref()?
                    .frame
                    .as_ref()
                    .map(|frame| frame.len())
            })
            .sum();
        let target = self.nodes.get_mut(&node).ok_or_else(|| {
            host_error(
                ErrorKind::ExpiredHandle,
                "UI node does not belong to this instance",
            )
        })?;
        let Some(canvas) = target.canvas.as_mut() else {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "the node is not a canvas",
            ));
        };
        if bgra.len() != canvas.width as usize * canvas.height as usize * 4 {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "a frame is exactly width * height * 4 bytes",
            ));
        }
        if others + bgra.len() > MAX_CANVAS_BYTES {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "canvas frames exceed the extension's 32 MiB budget",
            ));
        }
        canvas.revision += 1;
        canvas.frame = Some(bgra.into());
        self.dirty = true;
        Ok(())
    }

    /// Turn an owned node into a vertical scroll area, or with `None` back into a plain
    /// node. The host does not measure the children, so the extension gives the height of
    /// the content, and the node needs an explicit size.
    pub fn set_scroll(&mut self, node: u64, scroll: Option<UiScroll>) -> Result<(), HostError> {
        let target = self.owned_node_mut(node)?;
        if let Some(scroll) = &scroll {
            if !scroll.content_height.is_finite()
                || !(0.0..=MAX_CONTENT_HEIGHT).contains(&scroll.content_height)
            {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "scroll content is 0 to 1,000,000 pixels tall",
                ));
            }
            let sized = |size: Option<f32>| size.is_some_and(|size| size > 0.0);
            if !sized(target.description.width) || !sized(target.description.height) {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "a scroll area needs an explicit width and height",
                ));
            }
        }
        let same = target.scroll.as_ref().map(|s| s.content_height.to_bits())
            == scroll.as_ref().map(|s| s.content_height.to_bits());
        if !same {
            target.scroll = scroll;
            self.dirty = true;
        }
        Ok(())
    }

    /// Say which row of its parent list `node` is. A second node claiming the same row of
    /// the same list takes it over, so the extension never has to untag the old one first.
    pub fn set_row(&mut self, node: u64, index: Option<u32>) -> Result<(), HostError> {
        self.budget()?;
        let parent = match self.nodes.get(&node) {
            None => {
                return Err(host_error(
                    ErrorKind::ExpiredHandle,
                    "UI node does not belong to this instance",
                ));
            }
            Some(UiNode {
                parent: UiParent::Node(parent),
                ..
            }) => *parent,
            Some(_) => {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "only a child of a list can be a row",
                ));
            }
        };
        if let Some(index) = index {
            let count = self
                .nodes
                .get(&parent)
                .and_then(|list| list.rows.as_ref())
                .map(|rows| rows.count);
            if count.is_none_or(|count| index >= count) {
                return Err(host_error(
                    ErrorKind::InvalidEdit,
                    "the row is outside its parent list, or the parent is not a list",
                ));
            }
            let taken: Vec<u64> = self
                .nodes
                .values()
                .filter(|other| {
                    other.node != node
                        && other.row == Some(index)
                        && matches!(other.parent, UiParent::Node(p) if p == parent)
                })
                .map(|other| other.node)
                .collect();
            for other in taken {
                if let Some(other) = self.nodes.get_mut(&other) {
                    other.row = None;
                }
            }
        }
        let target = self.nodes.get_mut(&node).expect("checked above");
        if target.row != index {
            target.row = index;
            self.dirty = true;
        }
        Ok(())
    }

    pub fn animate(&mut self, node: u64, animation: MotionAnimation) -> Result<(), HostError> {
        self.animate_at(node, animation, std::time::Instant::now())
    }
    fn animate_at(
        &mut self,
        node: u64,
        animation: MotionAnimation,
        now: std::time::Instant,
    ) -> Result<(), HostError> {
        check_animation(&animation)?;
        let animated = self
            .nodes
            .values()
            .filter(|other| {
                other.node != node
                    && other
                        .motion
                        .animation
                        .as_ref()
                        .is_some_and(|(_, animation)| {
                            animation.iterations.is_none_or(|iterations| {
                                let duration = u64::from(animation.delay_ms)
                                    + u64::from(animation.duration_ms) * u64::from(iterations);
                                other.motion.started_at.is_some_and(|start| {
                                    now.saturating_duration_since(start)
                                        < std::time::Duration::from_millis(duration)
                                })
                            })
                        })
            })
            .count();
        if animated >= MAX_ANIMATED_NODES {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "too many nodes are animated at once",
            ));
        }
        let target = self.owned_node_mut(node)?;
        target.motion.revision += 1;
        target.motion.animation = Some((target.motion.revision, animation));
        target.motion.started_at = Some(now);
        self.dirty = true;
        Ok(())
    }
    pub fn stop_motion(&mut self, node: u64) -> Result<(), HostError> {
        let target = self.owned_node_mut(node)?;
        if target.motion.animation.take().is_some() {
            target.motion.started_at = None;
            target.motion.revision += 1;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn set_resting(
        &mut self,
        node: u64,
        property: MotionProperty,
        value: f32,
    ) -> Result<(), HostError> {
        if !value_allowed(property, value) {
            return Err(motion_error("a motion value is out of range"));
        }
        let target = self.owned_node_mut(node)?;
        match target
            .motion
            .resting
            .iter_mut()
            .find(|(existing, _)| *existing == property)
        {
            Some((_, current)) => *current = value,
            None => target.motion.resting.push((property, value)),
        }
        target.motion.revision += 1;
        self.dirty = true;
        Ok(())
    }
    pub fn smooth(&mut self, node: u64, smoothing: MotionSmoothing) -> Result<(), HostError> {
        if smoothing.duration_ms > MAX_MOTION_MS || !easing_allowed(&smoothing.easing) {
            return Err(motion_error("invalid smoothing"));
        }
        let target = self.owned_node_mut(node)?;
        target
            .motion
            .smoothing
            .retain(|existing| existing.property != smoothing.property);
        if smoothing.duration_ms > 0 {
            target.motion.smoothing.push(smoothing);
        }
        target.motion.revision += 1;
        self.dirty = true;
        Ok(())
    }
    pub fn place(&mut self, node: u64, placement: UiPlacement) -> Result<(), HostError> {
        self.budget()?;
        if !self.nodes.contains_key(&node) {
            return Err(host_error(
                ErrorKind::ExpiredHandle,
                "UI node does not belong to this instance",
            ));
        }
        let (parent, root_placement, sibling) = self.resolve_placement(node, &placement)?;
        // Reparenting an existing subtree must obey the same depth limit as
        // creation. Validate the proposed graph before changing either map.
        if self.nodes[&node].shared.is_some() && root_placement.is_none() {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "a shared root must remain placed against a public target",
            ));
        }
        self.check_depth_with(node, &parent)?;
        match sibling {
            Some(target) => self.order_siblings(node, target, &placement),
            None => {
                self.sibling_orders.remove(&node);
            }
        }
        let current = self.nodes.get_mut(&node).unwrap();
        current.parent = parent;
        current.placement = root_placement;
        self.dirty = true;
        Ok(())
    }

    /// Where `placement` puts `node`: its parent, the placement kept on the
    /// node (none when it joins another node's parent) and the sibling anchor.
    #[allow(clippy::type_complexity)]
    fn resolve_placement(
        &self,
        node: u64,
        placement: &UiPlacement,
    ) -> Result<(UiParent, Option<UiPlacement>, Option<u64>), HostError> {
        let mut parent = UiParent::Mount("ui.detached".into());
        let mut root_placement = Some(placement.clone());
        let mut sibling = None;
        match &placement.target {
            UiTarget::PublicId(id) => {
                if id.is_empty()
                    || id.len() > 256
                    || id.contains('\0')
                    || id.starts_with("ext.")
                    || id == "ui.detached"
                {
                    return Err(host_error(
                        ErrorKind::InvalidEdit,
                        "invalid public UI target",
                    ));
                }
            }
            UiTarget::Node(target) => {
                let target_node = self.nodes.get(target).ok_or_else(|| {
                    host_error(
                        ErrorKind::ExpiredHandle,
                        "UI target does not belong to this instance",
                    )
                })?;
                let mut pending = vec![*target];
                let mut seen = std::collections::BTreeSet::new();
                while let Some(current) = pending.pop() {
                    if current == node {
                        return Err(host_error(
                            ErrorKind::InvalidEdit,
                            "UI placement would create a cycle",
                        ));
                    }
                    if !seen.insert(current) {
                        continue;
                    }
                    if let Some(current) = self.nodes.get(&current) {
                        if let UiParent::Node(parent) = current.parent {
                            pending.push(parent);
                        }
                        if let Some(UiPlacement {
                            target: UiTarget::Node(target),
                            ..
                        }) = &current.placement
                        {
                            pending.push(*target);
                        }
                    }
                }
                if matches!(placement.relation, UiRelation::Append) {
                    if !matches!(
                        target_node.description.kind,
                        UiKind::Block | UiKind::Row | UiKind::Column | UiKind::Button
                    ) {
                        return Err(host_error(
                            ErrorKind::InvalidEdit,
                            "this widget cannot contain children",
                        ));
                    }
                    parent = UiParent::Node(*target);
                    root_placement = None;
                } else if target_node.placement.is_none() {
                    parent = target_node.parent.clone();
                    root_placement = None;
                }
                sibling = Some(*target);
            }
        }
        Ok((parent, root_placement, sibling))
    }

    /// Reparenting an existing subtree must obey the same depth limit as
    /// creation. Validates the proposed graph before either map changes.
    fn check_depth_with(&self, node: u64, parent: &UiParent) -> Result<(), HostError> {
        for candidate in self.nodes.keys() {
            let mut current = Some(*candidate);
            let mut depth = 0;
            while let Some(id) = current {
                depth += 1;
                if depth > 16 {
                    return Err(host_error(
                        ErrorKind::LimitExceeded,
                        "UI depth budget exceeded",
                    ));
                }
                let proposed = if id == node {
                    parent
                } else {
                    &self.nodes[&id].parent
                };
                current = match proposed {
                    UiParent::Node(id) => Some(*id),
                    _ => None,
                };
            }
        }
        Ok(())
    }

    /// Records `node` among the siblings anchored at `target` and rebuilds
    /// the draw sequence around them.
    fn order_siblings(&mut self, node: u64, target: u64, placement: &UiPlacement) {
        self.sibling_orders.remove(&node);
        self.sequence.retain(|id| *id != node);
        let side = match placement.relation {
            UiRelation::Before => 0,
            UiRelation::After => 1,
            UiRelation::Append => 2,
        };
        self.sibling_orders
            .insert(node, (target, side, placement.order));
        let mut group: Vec<_> = self
            .sibling_orders
            .iter()
            .filter(|(_, (anchor, relation, _))| *anchor == target && *relation == side)
            .map(|(id, (_, _, order))| (*id, *order))
            .collect();
        group.sort_by(|(a, ao), (b, bo)| {
            (ao, self.nodes[a].description.id.as_str())
                .cmp(&(bo, self.nodes[b].description.id.as_str()))
        });
        self.sequence
            .retain(|id| !group.iter().any(|(member, _)| member == id));
        let index = if matches!(placement.relation, UiRelation::Append) {
            self.sequence.len()
        } else {
            self.sequence.iter().position(|id| *id == target).unwrap()
                + usize::from(matches!(placement.relation, UiRelation::After))
        };
        self.sequence
            .splice(index..index, group.into_iter().map(|(id, _)| id));
    }

    pub fn update(&mut self, node: u64, description: UiDescription) -> Result<(), HostError> {
        self.budget()?;
        let old = self.nodes.get(&node).ok_or_else(|| {
            host_error(
                ErrorKind::ExpiredHandle,
                "UI node does not belong to this instance",
            )
        })?;
        if old.description.id != description.id {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "UI identity cannot be changed",
            ));
        }
        if !matches!(
            description.kind,
            UiKind::Block | UiKind::Row | UiKind::Column | UiKind::Button
        ) && self
            .nodes
            .values()
            .any(|n| matches!(n.parent, UiParent::Node(id) if id == node))
        {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "a parent widget must keep its children",
            ));
        }
        self.validate(&description, Some(node))?;
        self.nodes.get_mut(&node).unwrap().description = description;
        self.dirty = true;
        Ok(())
    }
    pub fn remove(&mut self, node: u64) -> Result<(), HostError> {
        self.budget()?;
        if !self.nodes.contains_key(&node) {
            return Err(host_error(
                ErrorKind::ExpiredHandle,
                "UI node does not belong to this instance",
            ));
        }
        let mut gone = std::collections::BTreeSet::from([node]);
        loop {
            let descendants = self
                .nodes
                .values()
                .filter_map(|n| match n.parent {
                    UiParent::Node(parent) if gone.contains(&parent) && !gone.contains(&n.node) => {
                        Some(n.node)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            if descendants.is_empty() {
                break;
            }
            gone.extend(descendants);
        }
        self.nodes.retain(|id, _| !gone.contains(id));
        self.sequence.retain(|id| !gone.contains(id));
        self.sibling_orders
            .retain(|id, (target, _, _)| !gone.contains(id) && !gone.contains(target));
        self.dirty = true;
        Ok(())
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn take(&mut self) -> Option<Vec<UiNode>> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        Some(
            self.sequence
                .iter()
                .filter_map(|id| self.nodes.get(id).cloned())
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn props(id: &str) -> UiDescription {
        UiDescription {
            id: id.into(),
            kind: UiKind::Block,
            text: None,
            icon: None,
            foreground: None,
            background: Some(0x123abc),
            width: None,
            height: None,
            padding: 0.0,
            gap: 0.0,
            visible: true,
            label: None,
        }
    }
    #[test]
    fn mounts_ownership_identity_and_invalid_updates_are_checked_atomically() {
        let mut tree = Tree::default();
        assert!(
            tree.create(UiParent::Mount("statusbar".into()), props("x"))
                .is_err()
        );
        assert!(tree.create(UiParent::Node(99), props("x")).is_err());
        let parent = tree
            .create(UiParent::Mount("statusbar.extensions".into()), props("x"))
            .unwrap();
        let child = tree.create(UiParent::Node(parent), props("child")).unwrap();
        assert!(tree.create(UiParent::Node(parent), props("child")).is_err());
        let mut invalid = props("x");
        invalid.width = Some(f32::NAN);
        assert!(tree.update(parent, invalid).is_err());
        assert!(tree.update(parent, props("renamed")).is_err());
        assert_eq!(tree.nodes[&parent].description.id, "x");
        tree.remove(parent).unwrap();
        assert!(tree.nodes.is_empty());
        assert!(tree.update(child, props("child")).is_err());
    }
    #[test]
    fn owned_node_cursor_can_be_set_and_cleared() {
        let mut tree = Tree::default();
        let node = tree
            .create(UiParent::Mount("ui.detached".into()), props("handle"))
            .unwrap();
        assert_eq!(tree.take().unwrap()[0].cursor, None);

        let resize = Some(UiCursor::ResizeHorizontal);
        tree.set_cursor(node, resize).unwrap();
        assert_eq!(tree.take().unwrap()[0].cursor, resize);
        tree.set_cursor(node, resize).unwrap();
        assert!(tree.take().is_none());
        tree.set_cursor(node, None).unwrap();
        assert_eq!(tree.take().unwrap()[0].cursor, None);

        tree.remove(node).unwrap();
        assert!(tree.set_cursor(node, resize).is_err());
    }

    fn styled(grow: Option<f32>, foreground: Option<StyleColor>) -> UiStyle {
        UiStyle {
            layout: StyleLayout {
                grow,
                shrink: None,
                align_self: None,
                align_items: None,
                justify: None,
                wrap: None,
            },
            text: StyleText {
                family: None,
                size: None,
                weight: None,
                wrap: None,
            },
            colors: StyleColors {
                foreground,
                background: None,
            },
        }
    }
    fn rows(count: u32) -> UiRows {
        UiRows {
            count,
            row_height: 24.0,
            selected: None,
        }
    }
    #[test]
    fn a_canvas_takes_exact_frames_within_a_budget_and_a_resize_drops_the_frame() {
        use bindings::loog::ui::canvas::Spec;
        let mut tree = Tree::default();
        let mut sized = props("surface");
        sized.width = Some(100.0);
        sized.height = Some(100.0);
        let canvas = tree
            .create(UiParent::Mount("ui.detached".into()), sized)
            .unwrap();
        let plain = tree
            .create(UiParent::Mount("ui.detached".into()), props("plain"))
            .unwrap();
        let spec = |width, height| Some(Spec { width, height });
        assert!(tree.set_canvas(plain, spec(4, 4)).is_err());
        for bad in [(0, 4), (4, 0), (2049, 4)] {
            assert!(tree.set_canvas(canvas, spec(bad.0, bad.1)).is_err());
        }
        assert!(
            tree.present(canvas, vec![0; 64]).is_err(),
            "not a canvas yet"
        );
        tree.set_canvas(canvas, spec(4, 4)).unwrap();
        assert!(tree.present(canvas, vec![0; 63]).is_err());
        tree.present(canvas, vec![7; 64]).unwrap();
        tree.present(canvas, vec![8; 64]).unwrap();
        let taken = tree.take().unwrap();
        let shown = taken[0].canvas.as_ref().unwrap();
        assert_eq!(shown.revision, 2);
        assert_eq!(shown.frame.as_deref(), Some(&[8u8; 64][..]));

        tree.set_canvas(canvas, spec(4, 4)).unwrap();
        tree.take();
        tree.set_canvas(canvas, spec(2, 2)).unwrap();
        assert!(
            tree.take().unwrap()[0]
                .canvas
                .as_ref()
                .unwrap()
                .frame
                .is_none()
        );

        // Two full-size canvases of 16 MiB each fill the budget; a third byte does not fit.
        let mut second_props = props("second");
        second_props.width = Some(100.0);
        second_props.height = Some(100.0);
        let second = tree
            .create(UiParent::Mount("ui.detached".into()), second_props)
            .unwrap();
        tree.set_canvas(canvas, spec(2048, 2048)).unwrap();
        tree.set_canvas(second, spec(2048, 2048)).unwrap();
        tree.present(canvas, vec![0; 2048 * 2048 * 4]).unwrap();
        tree.present(second, vec![0; 2048 * 2048 * 4]).unwrap();
        let mut third_props = props("third");
        third_props.width = Some(100.0);
        third_props.height = Some(100.0);
        let third = tree
            .create(UiParent::Mount("ui.detached".into()), third_props)
            .unwrap();
        tree.set_canvas(third, spec(1, 1)).unwrap();
        assert!(
            tree.present(third, vec![0; 4]).is_err(),
            "two 16 MiB frames fill the budget"
        );
        tree.present(canvas, vec![0; 2048 * 2048 * 4]).unwrap();
        assert!(
            tree.present(second, vec![0; 2048 * 2048 * 4 + 4]).is_err(),
            "a frame of the wrong size is refused"
        );
    }
    #[test]
    fn a_scroll_area_needs_a_size_and_a_finite_content_height() {
        let mut tree = Tree::default();
        let mut sized = props("area");
        sized.width = Some(100.0);
        sized.height = Some(100.0);
        let area = tree
            .create(UiParent::Mount("ui.detached".into()), sized)
            .unwrap();
        let plain = tree
            .create(UiParent::Mount("ui.detached".into()), props("plain"))
            .unwrap();
        let spec = |content_height| Some(UiScroll { content_height });
        assert!(tree.set_scroll(plain, spec(500.0)).is_err());
        for bad in [-1.0, f32::NAN, f32::INFINITY, MAX_CONTENT_HEIGHT + 1.0] {
            assert!(tree.set_scroll(area, spec(bad)).is_err());
        }
        tree.set_scroll(area, spec(500.0)).unwrap();
        assert_eq!(
            tree.take().unwrap()[0]
                .scroll
                .as_ref()
                .map(|s| s.content_height),
            Some(500.0)
        );
        tree.set_scroll(area, spec(500.0)).unwrap();
        assert!(tree.take().is_none(), "the same height is no change");
        tree.set_scroll(area, None).unwrap();
        assert!(tree.take().unwrap()[0].scroll.is_none());
    }
    #[test]
    fn a_list_needs_a_size_and_valid_rows_and_a_row_claims_its_index_from_a_sibling() {
        let mut tree = Tree::default();
        let mut sized = props("list");
        sized.width = Some(200.0);
        sized.height = Some(240.0);
        let list = tree
            .create(UiParent::Mount("ui.detached".into()), sized)
            .unwrap();
        let unsized_node = tree
            .create(UiParent::Mount("ui.detached".into()), props("plain"))
            .unwrap();
        assert!(tree.set_rows(unsized_node, Some(rows(10))).is_err());
        for bad in [
            UiRows {
                row_height: 7.0,
                ..rows(10)
            },
            UiRows {
                row_height: 257.0,
                ..rows(10)
            },
            UiRows {
                row_height: f32::NAN,
                ..rows(10)
            },
            rows(MAX_ROWS + 1),
            UiRows {
                selected: Some(10),
                ..rows(10)
            },
        ] {
            assert!(tree.set_rows(list, Some(bad)).is_err());
        }
        tree.set_rows(list, Some(rows(1_000_000))).unwrap();

        let first = tree.create(UiParent::Node(list), props("a")).unwrap();
        let second = tree.create(UiParent::Node(list), props("b")).unwrap();
        tree.set_row(first, Some(7)).unwrap();
        tree.set_row(second, Some(7)).unwrap();
        let taken = tree.take().unwrap();
        let row_of = |id: u64| taken.iter().find(|n| n.node == id).unwrap().row;
        assert_eq!(row_of(second), Some(7));
        assert_eq!(row_of(first), None, "the earlier claimant lost the row");

        assert!(tree.set_row(second, Some(1_000_000)).is_err());
        assert!(tree.set_row(list, Some(0)).is_err(), "a root is no row");
        let loose = tree
            .create(UiParent::Node(unsized_node), props("c"))
            .unwrap();
        assert!(
            tree.set_row(loose, Some(0)).is_err(),
            "its parent is no list"
        );

        tree.set_rows(list, Some(rows(1_000_000))).unwrap();
        tree.take();
        tree.set_rows(list, Some(rows(1_000_000))).unwrap();
        assert!(tree.take().is_none(), "the same list is no change");
    }
    #[test]
    fn owned_node_style_is_replaced_whole_validated_and_cleared() {
        let mut tree = Tree::default();
        let node = tree
            .create(UiParent::Mount("ui.detached".into()), props("panel"))
            .unwrap();
        assert!(tree.take().unwrap()[0].style.is_none());

        let themed = Some(styled(
            Some(1.0),
            Some(StyleColor::Role(StyleColorRole::MutedForeground)),
        ));
        tree.set_style(node, themed.clone()).unwrap();
        let taken = tree.take().unwrap();
        let set = taken[0].style.as_ref().unwrap();
        assert_eq!(set.layout.grow, Some(1.0));
        assert!(matches!(
            set.colors.foreground,
            Some(StyleColor::Role(StyleColorRole::MutedForeground))
        ));
        tree.set_style(node, themed.clone()).unwrap();
        assert!(tree.take().is_none(), "an unchanged style is not a change");

        for bad in [
            styled(Some(f32::NAN), None),
            styled(Some(-1.0), None),
            styled(Some(65.0), None),
            styled(None, Some(StyleColor::Rgb(0x1_00_00_00))),
        ] {
            assert!(tree.set_style(node, Some(bad)).is_err());
        }
        assert!(
            tree.take().is_none(),
            "a refused style leaves the previous one"
        );

        tree.set_style(node, None).unwrap();
        assert!(tree.take().unwrap()[0].style.is_none());
        tree.remove(node).unwrap();
        assert!(tree.set_style(node, themed).is_err());
    }

    #[test]
    fn operations_and_depth_have_independent_budgets() {
        let mut tree = Tree::default();
        let mut parent = UiParent::Mount("statusbar.extensions".into());
        for index in 0..16 {
            let id = tree.create(parent, props(&format!("n{index}"))).unwrap();
            parent = UiParent::Node(id);
        }
        assert!(tree.create(parent, props("too-deep")).is_err());
        tree.begin_round();
        for _ in 0..64 {
            tree.update(1, props("n0")).unwrap();
        }
        assert!(tree.update(1, props("n0")).is_err());
        tree.begin_round();
        assert!(tree.update(1, props("n0")).is_ok());
    }

    #[test]
    fn shared_publication_is_owned_bounded_and_atomic() {
        let mut tree = Tree::default();
        let root = tree
            .create(UiParent::Mount("ui.detached".into()), props("region"))
            .unwrap();
        let contribution = || UiContribution {
            key: "example.region.v1".into(),
            contexts: Some(vec!["b".into(), "a".into(), "a".into()]),
            priority: 7,
        };
        assert!(
            tree.publish_shared(root, contribution()).is_err(),
            "requires explicit placement"
        );
        tree.place(
            root,
            UiPlacement {
                target: UiTarget::PublicId("native.anchor".into()),
                relation: UiRelation::Before,
                order: 10,
            },
        )
        .unwrap();
        assert!(tree.publish_shared(999, contribution()).is_err());
        tree.publish_shared(root, contribution()).unwrap();
        assert_eq!(
            tree.nodes[&root]
                .shared
                .as_ref()
                .unwrap()
                .contexts
                .as_ref()
                .unwrap(),
            &["a", "b"]
        );
        let mut bad = contribution();
        bad.key.clear();
        assert!(tree.publish_shared(root, bad).is_err());
        let mut bad = contribution();
        bad.contexts = Some(vec!["large".repeat(1000)]);
        assert!(tree.publish_shared(root, bad).is_err());
        assert_eq!(tree.nodes[&root].shared.as_ref().unwrap().priority, 7);
        tree.remove(root).unwrap();
        assert!(tree.nodes.is_empty());
    }

    fn spin() -> MotionAnimation {
        MotionAnimation {
            tracks: vec![MotionTrack {
                property: MotionProperty::Rotation,
                keyframes: vec![
                    MotionKeyframe {
                        offset: 0.0,
                        value: 0.0,
                    },
                    MotionKeyframe {
                        offset: 1.0,
                        value: 360.0,
                    },
                ],
                easing: MotionEasing::Linear,
            }],
            duration_ms: 900,
            delay_ms: 0,
            iterations: None,
            direction: MotionDirection::Normal,
            hold: false,
        }
    }

    #[test]
    fn an_animation_is_checked_whole_and_replaces_the_running_one() {
        let mut tree = Tree::default();
        let node = tree
            .create(UiParent::Mount("ui.detached".into()), props("icon"))
            .unwrap();
        tree.animate(node, spin()).unwrap();
        let started = tree.nodes[&node].motion.animation.as_ref().unwrap().0;
        tree.animate(node, spin()).unwrap();
        assert!(tree.nodes[&node].motion.animation.as_ref().unwrap().0 > started);

        let mut bad = spin();
        bad.tracks[0].keyframes[1].offset = 0.5; // never reaches 1
        assert!(tree.animate(node, bad).is_err());
        let mut bad = spin();
        bad.tracks[0].keyframes[1].value = f32::NAN;
        assert!(tree.animate(node, bad).is_err());
        let mut bad = spin();
        bad.duration_ms = 0;
        assert!(tree.animate(node, bad).is_err());
        let mut bad = spin();
        bad.tracks.push(bad.tracks[0].clone()); // two tracks for one property
        assert!(tree.animate(node, bad).is_err());
        let mut bad = spin();
        bad.tracks[0].easing = MotionEasing::CubicBezier((2.0, 0.0, 0.5, 1.0));
        assert!(tree.animate(node, bad).is_err());
        // A refused request leaves the running animation alone.
        assert!(tree.nodes[&node].motion.animation.is_some());

        tree.stop_motion(node).unwrap();
        assert!(tree.nodes[&node].motion.animation.is_none());
        assert!(tree.animate(99, spin()).is_err());
    }

    #[test]
    fn resting_values_and_smoothing_are_bounded_and_per_property() {
        let mut tree = Tree::default();
        let node = tree
            .create(UiParent::Mount("ui.detached".into()), props("switch"))
            .unwrap();
        tree.set_resting(node, MotionProperty::TranslateX, 12.0)
            .unwrap();
        tree.set_resting(node, MotionProperty::TranslateX, 14.0)
            .unwrap();
        assert_eq!(tree.nodes[&node].motion.resting.len(), 1);
        assert!(
            tree.set_resting(node, MotionProperty::Opacity, 1.5)
                .is_err()
        );
        assert!(
            tree.set_resting(node, MotionProperty::ScaleX, -1.0)
                .is_err()
        );
        let smoothing = |duration_ms| MotionSmoothing {
            property: MotionProperty::TranslateX,
            duration_ms,
            easing: MotionEasing::Linear,
        };
        tree.smooth(node, smoothing(150)).unwrap();
        tree.smooth(node, smoothing(200)).unwrap();
        assert_eq!(tree.nodes[&node].motion.smoothing.len(), 1);
        assert_eq!(tree.nodes[&node].motion.smoothing[0].duration_ms, 200);
        tree.smooth(node, smoothing(0)).unwrap();
        assert!(tree.nodes[&node].motion.smoothing.is_empty());
    }

    #[test]
    fn only_a_few_nodes_animate_at_once_and_each_request_counts_as_an_operation() {
        let mut tree = Tree::default();
        let mut nodes = Vec::new();
        for index in 0..17 {
            nodes.push(
                tree.create(
                    UiParent::Mount("ui.detached".into()),
                    props(&format!("n{index}")),
                )
                .unwrap(),
            );
            tree.begin_round();
        }
        for node in &nodes[..16] {
            tree.animate(*node, spin()).unwrap();
        }
        assert!(tree.animate(nodes[16], spin()).is_err());
        // Replacing an animation does not count as a new animated node.
        tree.animate(nodes[0], spin()).unwrap();
        tree.begin_round();
        for _ in 0..64 {
            tree.stop_motion(nodes[0]).unwrap();
        }
        assert!(tree.stop_motion(nodes[0]).is_err());
    }

    #[test]
    fn owned_append_orders_by_priority_and_identity_across_moves() {
        let mut tree = Tree::default();
        let root = tree
            .create(UiParent::Mount("ui.detached".into()), props("root"))
            .unwrap();
        let z = tree.create(UiParent::Node(root), props("z")).unwrap();
        let b = tree.create(UiParent::Node(root), props("b")).unwrap();
        let a = tree.create(UiParent::Node(root), props("a")).unwrap();
        for (node, order) in [(z, 10), (b, -1), (a, -1)] {
            tree.place(
                node,
                UiPlacement {
                    target: UiTarget::Node(root),
                    relation: UiRelation::Append,
                    order,
                },
            )
            .unwrap();
        }
        let children = |snapshot: Vec<UiNode>| {
            snapshot
                .into_iter()
                .filter(|node| matches!(node.parent, UiParent::Node(id) if id == root))
                .map(|node| node.description.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(children(tree.take().unwrap()), ["a", "b", "z"]);
        tree.place(
            z,
            UiPlacement {
                target: UiTarget::Node(root),
                relation: UiRelation::Append,
                order: -2,
            },
        )
        .unwrap();
        assert_eq!(children(tree.take().unwrap()), ["z", "a", "b"]);
        tree.remove(root).unwrap();
        assert!(tree.nodes.is_empty());
    }

    #[test]
    fn relative_placement_checks_ownership_cycles_and_preserves_identity() {
        let mut tree = Tree::default();
        let root = tree
            .create(UiParent::Mount("ui.detached".into()), props("root"))
            .unwrap();
        let child = tree.create(UiParent::Node(root), props("child")).unwrap();
        let public = UiPlacement {
            target: UiTarget::PublicId("toolbar.any-component".into()),
            relation: UiRelation::Before,
            order: 10,
        };
        tree.place(root, public).unwrap();
        assert!(
            tree.place(
                root,
                UiPlacement {
                    target: UiTarget::Node(child),
                    relation: UiRelation::Append,
                    order: 0
                }
            )
            .is_err()
        );
        assert!(
            tree.place(
                child,
                UiPlacement {
                    target: UiTarget::Node(999),
                    relation: UiRelation::After,
                    order: 0
                }
            )
            .is_err()
        );
        assert!(
            tree.place(
                child,
                UiPlacement {
                    target: UiTarget::PublicId("ext.5:other.status".into()),
                    relation: UiRelation::Before,
                    order: 0
                }
            )
            .is_err()
        );
        let sibling = tree
            .create(UiParent::Mount("ui.detached".into()), props("sibling"))
            .unwrap();
        tree.place(
            sibling,
            UiPlacement {
                target: UiTarget::Node(root),
                relation: UiRelation::Before,
                order: 0,
            },
        )
        .unwrap();
        assert!(
            tree.place(
                root,
                UiPlacement {
                    target: UiTarget::Node(sibling),
                    relation: UiRelation::After,
                    order: 0
                }
            )
            .is_err()
        );
        let snapshot = tree.take().unwrap();
        assert!(
            snapshot
                .iter()
                .any(|node| node.node == root && node.placement.is_some())
        );
        assert!(tree.nodes.contains_key(&child));
        tree.remove(root).unwrap();
        assert!(!tree.nodes.contains_key(&child));
        assert!(tree.nodes.contains_key(&sibling));
    }

    #[test]
    fn finished_finite_animations_release_slots_without_losing_the_held_request() {
        use std::time::{Duration, Instant};
        let mut tree = Tree::default();
        let started = Instant::now();
        let mut nodes = Vec::new();
        for index in 0..17 {
            nodes.push(
                tree.create(
                    UiParent::Mount("ui.detached".into()),
                    props(&format!("finite-{index}")),
                )
                .unwrap(),
            );
        }
        let finite = || MotionAnimation {
            duration_ms: 100,
            delay_ms: 50,
            iterations: Some(2),
            hold: true,
            ..spin()
        };
        tree.begin_round();
        for node in &nodes[..16] {
            tree.animate_at(*node, finite(), started).unwrap();
        }
        assert!(
            tree.animate_at(nodes[16], spin(), started + Duration::from_millis(249))
                .is_err()
        );
        tree.animate_at(nodes[16], spin(), started + Duration::from_millis(250))
            .unwrap();
        assert!(
            tree.nodes[&nodes[0]]
                .motion
                .animation
                .as_ref()
                .unwrap()
                .1
                .hold
        );
        assert_eq!(tree.nodes[&nodes[0]].motion.started_at, Some(started));
    }
}
