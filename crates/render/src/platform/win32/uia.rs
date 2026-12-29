//! UI Automation: what screen readers and other assistive technology see.
//!
//! The window keeps a snapshot of the application's [`AccessNode`]s, and only
//! once something has asked for it. Providers answer from the snapshot, so
//! they never touch the application while it is busy, and what they are asked
//! to do is posted back to the window as a message. Everything here runs on the
//! window's thread.

use super::ffi::*;
use crate::access::{AccessNode, Action, Role};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

pub const WM_GETOBJECT: u32 = 0x003D;
/// Carries a boxed `(id, Action)`.
pub const WM_ACCESS_ACTION: u32 = 0x8000 + 2;
const ROOT_OBJECT_ID: i32 = -25;

pub(super) const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
const E_POINTER: HRESULT = 0x8000_4003u32 as i32;
const E_NOT_ENABLED: HRESULT = 0x8004_0200u32 as i32;
pub(super) const E_NOT_AVAILABLE: HRESULT = 0x8004_0201u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct UiaRect {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl UiaRect {
    pub(super) fn parts(&self) -> [f64; 4] {
        [self.left, self.top, self.width, self.height]
    }
}

#[repr(C)]
pub struct Variant {
    pub(super) kind: u16,
    pub(super) reserved: [u16; 3],
    pub(super) data: [u64; 2],
}

const VT_I4: u16 = 3;
const VT_BSTR: u16 = 8;
const VT_BOOL: u16 = 11;

#[link(name = "uiautomationcore")]
extern "system" {
    fn UiaReturnRawElementProvider(hwnd: HWND, wparam: usize, lparam: isize, provider: *mut c_void) -> isize;
    fn UiaHostProviderFromHwnd(hwnd: HWND, out: *mut *mut c_void) -> HRESULT;
    fn UiaRaiseAutomationEvent(provider: *mut c_void, event: i32) -> HRESULT;
    fn UiaClientsAreListening() -> i32;
    fn UiaRaiseNotificationEvent(provider: *mut c_void, kind: i32, processing: i32, words: *mut u16, activity: *mut u16) -> HRESULT;
}

#[link(name = "oleaut32")]
extern "system" {
    fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16;
    fn SysFreeString(text: *mut u16);
    fn SafeArrayCreateVector(kind: u16, lower: i32, count: u32) -> *mut c_void;
    fn SafeArrayPutElement(array: *mut c_void, index: *const i32, value: *const c_void) -> HRESULT;
}

#[link(name = "user32")]
extern "system" {
    fn ClientToScreen(hwnd: HWND, point: *mut POINT) -> i32;
}

struct Tree {
    nodes: Vec<AccessNode>,
    scale: f32,
}

thread_local! {
    static TREES: RefCell<HashMap<usize, Rc<Tree>>> = RefCell::new(HashMap::new());
}

fn tree(hwnd: HWND) -> Option<Rc<Tree>> {
    TREES.with(|t| t.borrow().get(&(hwnd as usize)).cloned())
}

/// Replaces the snapshot, telling listeners about a new focus or layout.
pub fn publish(hwnd: HWND, nodes: Vec<AccessNode>, scale: f32) {
    let old = tree(hwnd);
    let focus = |nodes: &[AccessNode]| nodes.iter().find(|n| n.focused).map(|n| n.id);
    let focused = focus(&nodes);
    let moved = old.as_ref().is_some_and(|o| focus(&o.nodes) != focused);
    let changed = old.as_ref().is_some_and(|o| {
        o.nodes.len() != nodes.len() || o.nodes.iter().zip(&nodes).any(|(a, b)| a.id != b.id)
    });
    // What was written and where the caret went, in the control with the keys.
    let (mut written, mut moved_within) = (false, false);
    if let Some(now) = nodes.iter().find(|n| n.focused && n.text.is_some()) {
        let before = old.as_ref().and_then(|o| o.nodes.iter().find(|n| n.id == now.id)?.text.as_ref());
        if let (Some(before), Some(text)) = (before, &now.text) {
            written = before.text != text.text;
            moved_within = (before.anchor, before.caret) != (text.anchor, text.caret);
        }
    }
    TREES.with(|t| t.borrow_mut().insert(hwnd as usize, Rc::new(Tree { nodes, scale })));
    if unsafe { UiaClientsAreListening() } == 0 {
        return;
    }
    let raise = |id: Option<u64>, event: i32| unsafe {
        let element = Element::new(hwnd, id);
        UiaRaiseAutomationEvent(element, event);
        release(element);
    };
    if changed {
        raise(None, 20008); // layout invalidated
    }
    if let Some(id) = focused.filter(|_| moved) {
        raise(Some(id), 20005); // focus changed
    }
    if written {
        raise(focused, 20015); // text changed
    }
    if moved_within {
        raise(focused, 20014); // text selection changed
    }
}

/// Has a screen reader say `words` once it is free to.
pub fn announce(hwnd: HWND, words: &str) {
    unsafe {
        if UiaClientsAreListening() == 0 {
            return;
        }
        let element = Element::new(hwnd, None);
        let (said, activity) = (bstr(words), bstr("announce"));
        // NotificationKind_Other, NotificationProcessing_All
        UiaRaiseNotificationEvent(element, 4, 2, said, activity);
        SysFreeString(said);
        SysFreeString(activity);
        release(element);
    }
}

pub(super) fn node(hwnd: HWND, id: u64) -> Option<AccessNode> {
    tree(hwnd)?.nodes.iter().find(|n| n.id == id).cloned()
}

/// A new `IRawElementProviderSimple` for a control.
pub(super) fn simple(hwnd: HWND, id: u64) -> *mut c_void {
    Element::new(hwnd, Some(id))
}

pub(super) fn post(hwnd: HWND, id: u64, action: Action) -> HRESULT {
    let element = Element { tables: [std::ptr::null(); INTERFACES], references: AtomicU32::new(1), hwnd, id: Some(id) };
    element.post(action)
}

/// Where a rectangle of the window is on the screen.
pub(super) fn on_screen(hwnd: HWND, rect: crate::Rect) -> UiaRect {
    let Some(tree) = tree(hwnd) else { return UiaRect::default() };
    let mut origin = POINT { x: 0, y: 0 };
    unsafe { ClientToScreen(hwnd, &mut origin) };
    let s = f64::from(tree.scale);
    UiaRect {
        left: f64::from(origin.x) + f64::from(rect.x) * s,
        top: f64::from(origin.y) + f64::from(rect.y) * s,
        width: f64::from(rect.w) * s,
        height: f64::from(rect.h) * s,
    }
}

/// A point of the screen in the window's logical pixels.
pub(super) fn to_window(hwnd: HWND, x: f64, y: f64) -> (f32, f32) {
    let Some(tree) = tree(hwnd) else { return (0.0, 0.0) };
    let mut origin = POINT { x: 0, y: 0 };
    unsafe { ClientToScreen(hwnd, &mut origin) };
    let s = f64::from(tree.scale);
    (((x - f64::from(origin.x)) / s) as f32, ((y - f64::from(origin.y)) / s) as f32)
}

/// The window is going away.
pub fn forget(hwnd: HWND) {
    TREES.with(|t| t.borrow_mut().remove(&(hwnd as usize)));
    unsafe {
        UiaReturnRawElementProvider(hwnd, 0, 0, null_mut());
    }
}

/// Whether this `WM_GETOBJECT` asks for UI Automation.
pub fn wants(lparam: isize) -> bool {
    lparam as i32 == ROOT_OBJECT_ID
}

/// Answers `WM_GETOBJECT`; [`publish`] must have been called.
pub fn respond(hwnd: HWND, wparam: usize, lparam: isize) -> isize {
    unsafe {
        // Calls arrive on this thread only if it has an apartment of its own.
        // COINIT_APARTMENTTHREADED; repeating it does no harm.
        CoInitializeEx(null_mut(), 0x2);
        let root = Element::new(hwnd, None);
        let result = UiaReturnRawElementProvider(hwnd, wparam, lparam, root);
        release(root);
        result
    }
}

// ---- the COM object -------------------------------------------------------

const SIMPLE: usize = 0;
const FRAGMENT: usize = 1;
const ROOT: usize = 2;
const INVOKE: usize = 3;
const TOGGLE: usize = 4;
const VALUE: usize = 5;
const SELECTION: usize = 6;
const EXPAND: usize = 7;
const RANGE: usize = 8;
const INTERFACES: usize = 9;
/// Handed out as an object of its own.
const TEXT: usize = INTERFACES;

const IIDS: [GUID; INTERFACES] = [
    guid(0xd6dd68d1_86fd_4332_8666_9abedea2d24c),
    guid(0xf7063da8_8359_439c_9297_bbc5299a7d87),
    guid(0x620ce2a5_ab8f_40a9_86cb_de3c75599b58),
    guid(0x54fcb24b_e18e_47a2_b4d3_eccbe77599a2),
    guid(0x56d00bd0_c4f4_433c_a836_1a52a57e0892),
    guid(0xc7935180_6fb3_4201_b174_7df73adbf64a),
    guid(0x2acad808_b2d4_452d_a407_91ff1ad167b2),
    guid(0xd847d3a5_cab0_4a98_8c32_ecb45c59ad24),
    guid(0x36dc7aef_33e6_4691_afe1_2be7274b3d33),
];
pub(super) const IID_UNKNOWN: GUID = guid(0x00000000_0000_0000_c000_000000000046);

/// One element: the window itself (`id` none) or one control.
#[repr(C)]
struct Element {
    tables: [*const c_void; INTERFACES],
    references: AtomicU32,
    hwnd: HWND,
    id: Option<u64>,
}

impl Element {
    /// Returns the `IRawElementProviderSimple` pointer, holding one reference.
    fn new(hwnd: HWND, id: Option<u64>) -> *mut c_void {
        let tables = [
            &SIMPLE_TABLE as *const SimpleTable as *const c_void,
            &FRAGMENT_TABLE as *const FragmentTable as *const c_void,
            &ROOT_TABLE as *const RootTable as *const c_void,
            &INVOKE_TABLE as *const InvokeTable as *const c_void,
            &TOGGLE_TABLE as *const ToggleTable as *const c_void,
            &VALUE_TABLE as *const ValueTable as *const c_void,
            &SELECTION_TABLE as *const SelectionTable as *const c_void,
            &EXPAND_TABLE as *const ExpandTable as *const c_void,
            &RANGE_TABLE as *const RangeTable as *const c_void,
        ];
        Box::into_raw(Box::new(Element { tables, references: AtomicU32::new(1), hwnd, id })).cast()
    }

    fn node(&self) -> Option<AccessNode> {
        let id = self.id?;
        tree(self.hwnd)?.nodes.iter().find(|n| n.id == id).cloned()
    }

    /// The same element seen through interface `which`, with a new reference.
    unsafe fn face(&self, which: usize) -> *mut c_void {
        self.references.fetch_add(1, Ordering::Relaxed);
        (self as *const Element as *const *const c_void).add(which) as *mut c_void
    }

    fn post(&self, action: Action) -> HRESULT {
        let Some(node) = self.node() else {
            return E_NOT_AVAILABLE;
        };
        if node.disabled {
            return E_NOT_ENABLED;
        }
        let message = Box::into_raw(Box::new((node.id, action)));
        unsafe {
            if PostMessageW(self.hwnd, WM_ACCESS_ACTION, message as usize, 0) == 0 {
                drop(Box::from_raw(message));
                return E_NOT_AVAILABLE;
            }
        }
        0
    }
}

/// The element behind a pointer to its interface number `WHICH`.
unsafe fn element<'a, const WHICH: usize>(this: *mut c_void) -> &'a Element {
    &*((this as *const *const c_void).sub(WHICH) as *const Element)
}

unsafe fn release(this: *mut c_void) {
    release_of::<SIMPLE>(this);
}

unsafe extern "system" fn query<const WHICH: usize>(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let e = element::<WHICH>(this);
    let same = |a: &GUID, b: &GUID| (a.0, a.1, a.2, a.3) == (b.0, b.1, b.2, b.3);
    let wanted = if same(&*iid, &IID_UNKNOWN) {
        Some(SIMPLE)
    } else {
        IIDS.iter().position(|i| same(&*iid, i))
    };
    // Only the window is a fragment root.
    match wanted.filter(|&w| w != ROOT || e.id.is_none()) {
        Some(w) => {
            *out = e.face(w);
            0
        }
        None => {
            *out = null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn add_ref<const WHICH: usize>(this: *mut c_void) -> u32 {
    element::<WHICH>(this).references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release_of<const WHICH: usize>(this: *mut c_void) -> u32 {
    let e = element::<WHICH>(this);
    let left = e.references.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(e as *const Element as *mut Element));
    }
    left
}

#[repr(C)]
pub(super) struct Unknown {
    pub(super) query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub(super) add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(super) release: unsafe extern "system" fn(*mut c_void) -> u32,
}

const fn unknown<const WHICH: usize>() -> Unknown {
    Unknown { query: query::<WHICH>, add_ref: add_ref::<WHICH>, release: release_of::<WHICH> }
}

pub(super) type Out<T> = unsafe extern "system" fn(*mut c_void, *mut T) -> HRESULT;
type Do = unsafe extern "system" fn(*mut c_void) -> HRESULT;

#[repr(C)]
struct SimpleTable {
    unknown: Unknown,
    options: Out<i32>,
    pattern: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> HRESULT,
    property: unsafe extern "system" fn(*mut c_void, i32, *mut Variant) -> HRESULT,
    host: Out<*mut c_void>,
}

#[repr(C)]
struct FragmentTable {
    unknown: Unknown,
    navigate: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> HRESULT,
    runtime_id: Out<*mut c_void>,
    bounds: Out<UiaRect>,
    embedded: Out<*mut c_void>,
    set_focus: Do,
    root: Out<*mut c_void>,
}

#[repr(C)]
struct RootTable {
    unknown: Unknown,
    from_point: unsafe extern "system" fn(*mut c_void, f64, f64, *mut *mut c_void) -> HRESULT,
    focus: Out<*mut c_void>,
}

#[repr(C)]
struct InvokeTable {
    unknown: Unknown,
    invoke: Do,
}

#[repr(C)]
struct ToggleTable {
    unknown: Unknown,
    toggle: Do,
    state: Out<i32>,
}

#[repr(C)]
struct ValueTable {
    unknown: Unknown,
    set: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    value: Out<*mut u16>,
    read_only: Out<i32>,
}

#[repr(C)]
struct SelectionTable {
    unknown: Unknown,
    select: Do,
    add: Do,
    remove: Do,
    is_selected: Out<i32>,
    container: Out<*mut c_void>,
}

#[repr(C)]
struct ExpandTable {
    unknown: Unknown,
    expand: Do,
    collapse: Do,
    state: Out<i32>,
}

static SIMPLE_TABLE: SimpleTable =
    SimpleTable { unknown: unknown::<SIMPLE>(), options, pattern, property, host };
static FRAGMENT_TABLE: FragmentTable = FragmentTable {
    unknown: unknown::<FRAGMENT>(),
    navigate,
    runtime_id,
    bounds,
    embedded,
    set_focus,
    root,
};
static ROOT_TABLE: RootTable = RootTable { unknown: unknown::<ROOT>(), from_point, focus };
static INVOKE_TABLE: InvokeTable = InvokeTable { unknown: unknown::<INVOKE>(), invoke };
static TOGGLE_TABLE: ToggleTable = ToggleTable { unknown: unknown::<TOGGLE>(), toggle, state: toggle_state };
static VALUE_TABLE: ValueTable =
    ValueTable { unknown: unknown::<VALUE>(), set: set_value, value: get_value, read_only };
static SELECTION_TABLE: SelectionTable = SelectionTable {
    unknown: unknown::<SELECTION>(),
    select,
    add: select,
    remove: nothing,
    is_selected,
    container,
};
static EXPAND_TABLE: ExpandTable =
    ExpandTable { unknown: unknown::<EXPAND>(), expand, collapse, state: expand_state };
static RANGE_TABLE: RangeTable = RangeTable {
    unknown: unknown::<RANGE>(),
    set: set_number,
    value: number_value,
    read_only: number_read_only,
    most: number_most,
    least: number_least,
    large: number_step,
    small: number_step,
};

#[repr(C)]
struct RangeTable {
    unknown: Unknown,
    set: unsafe extern "system" fn(*mut c_void, f64) -> HRESULT,
    value: Out<f64>,
    read_only: Out<i32>,
    most: Out<f64>,
    least: Out<f64>,
    large: Out<f64>,
    small: Out<f64>,
}

unsafe extern "system" fn set_number(this: *mut c_void, value: f64) -> HRESULT {
    element::<RANGE>(this).post(Action::SetValue(value.to_string()))
}

fn range_of(e: &Element) -> (f64, f64, f64) {
    let node = e.node();
    let (least, most) = node.as_ref().and_then(|n| n.range).unwrap_or((0.0, 0.0));
    let value = node.and_then(|n| n.value?.parse().ok()).unwrap_or(least);
    (least, most, value)
}

unsafe extern "system" fn number_value(this: *mut c_void, out: *mut f64) -> HRESULT {
    *out = range_of(element::<RANGE>(this)).2;
    0
}

unsafe extern "system" fn number_least(this: *mut c_void, out: *mut f64) -> HRESULT {
    *out = range_of(element::<RANGE>(this)).0;
    0
}

unsafe extern "system" fn number_most(this: *mut c_void, out: *mut f64) -> HRESULT {
    *out = range_of(element::<RANGE>(this)).1;
    0
}

unsafe extern "system" fn number_step(this: *mut c_void, out: *mut f64) -> HRESULT {
    let (least, most, _) = range_of(element::<RANGE>(this));
    *out = (most - least) / 20.0;
    0
}

unsafe extern "system" fn number_read_only(this: *mut c_void, out: *mut i32) -> HRESULT {
    *out = i32::from(element::<RANGE>(this).node().is_none_or(|n| n.disabled || n.role != Role::Slider));
    0
}

pub(super) fn wide(value: *const u16) -> String {
    let mut length = 0;
    unsafe {
        while !value.is_null() && *value.add(length) != 0 {
            length += 1;
        }
        if length == 0 {
            return String::new();
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(value, length))
    }
}

pub(super) fn bstr(value: &str) -> *mut u16 {
    let units: Vec<u16> = value.encode_utf16().collect();
    unsafe { SysAllocStringLen(units.as_ptr(), units.len() as u32) }
}

/// Which patterns a control answers to.
fn supports(n: &AccessNode, which: usize) -> bool {
    let radio = n.role == Role::Radio;
    match which {
        INVOKE => {
            matches!(n.role, Role::Button | Role::Link | Role::MenuItem | Role::ListItem | Role::Tab)
                && n.checked.is_none()
                && n.expanded.is_none()
        }
        TOGGLE => n.checked.is_some() && !radio,
        VALUE => {
            matches!(n.role, Role::TextField | Role::ComboBox | Role::Slider | Role::ProgressBar)
                || n.value.is_some()
        }
        SELECTION => radio || n.role == Role::Tab,
        EXPAND => n.expanded.is_some(),
        RANGE => n.range.is_some(),
        TEXT => n.text.is_some(),
        _ => false,
    }
}

fn control_type(role: Role) -> i32 {
    match role {
        Role::Button | Role::Switch => 50000,
        Role::Checkbox => 50002,
        Role::ComboBox => 50003,
        Role::TextField => 50004,
        Role::Link => 50005,
        Role::Image => 50006,
        Role::ListItem => 50007,
        Role::MenuItem => 50011,
        Role::ProgressBar => 50012,
        Role::Radio => 50013,
        Role::Slider => 50015,
        Role::Tab => 50019,
        Role::Text => 50020,
        Role::Group => 50026,
        Role::Separator => 50038,
        Role::Dialog => 50033,
        Role::Document => 50030,
    }
}

unsafe extern "system" fn options(_: *mut c_void, out: *mut i32) -> HRESULT {
    // Server side, called on the thread that made the provider.
    *out = 0x1 | 0x20;
    0
}

unsafe extern "system" fn pattern(this: *mut c_void, id: i32, out: *mut *mut c_void) -> HRESULT {
    let e = element::<SIMPLE>(this);
    let which = match id {
        10000 => INVOKE,
        10003 => RANGE,
        10014 => TEXT,
        10002 => VALUE,
        10005 => EXPAND,
        10010 => SELECTION,
        10015 => TOGGLE,
        _ => SIMPLE,
    };
    let has = e.node().is_some_and(|n| supports(&n, which));
    *out = match e.id {
        Some(id) if has && which == TEXT => super::uia_text::provider(e.hwnd, id),
        _ if has => e.face(which),
        _ => null_mut(),
    };
    0
}

unsafe extern "system" fn property(this: *mut c_void, id: i32, out: *mut Variant) -> HRESULT {
    let e = element::<SIMPLE>(this);
    out.write(Variant { kind: 0, reserved: [0; 3], data: [0; 2] });
    let number = |v: i32| out.write(Variant { kind: VT_I4, reserved: [0; 3], data: [v as u32 as u64, 0] });
    let flag = |v: bool| {
        let data = [if v { 0xffff } else { 0 }, 0];
        out.write(Variant { kind: VT_BOOL, reserved: [0; 3], data })
    };
    let string = |v: &str| out.write(Variant { kind: VT_BSTR, reserved: [0; 3], data: [bstr(v) as u64, 0] });
    let Some(n) = e.node() else {
        // The window's own name and type come from the host provider.
        return 0;
    };
    match id {
        30003 => number(control_type(n.role)),
        30005 => string(&n.name),
        30008 => flag(n.focused),
        30009 => flag(!n.disabled && !matches!(n.role, Role::Text | Role::Image | Role::Separator | Role::Group)),
        30010 => flag(!n.disabled),
        30011 => string(&format!("{:x}", n.id)),
        30016 | 30017 => flag(true),
        _ => {}
    }
    0
}

unsafe extern "system" fn host(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let e = element::<SIMPLE>(this);
    *out = null_mut();
    if e.id.is_none() {
        return UiaHostProviderFromHwnd(e.hwnd, out);
    }
    0
}

unsafe extern "system" fn navigate(this: *mut c_void, direction: i32, out: *mut *mut c_void) -> HRESULT {
    let e = element::<FRAGMENT>(this);
    *out = null_mut();
    let Some(tree) = tree(e.hwnd) else {
        return 0;
    };
    // Controls are the children of their group, and groups of the window.
    let at = e.id.and_then(|id| tree.nodes.iter().position(|n| n.id == id));
    let parent = at.map_or(0, |i| tree.nodes[i].parent);
    let beside = |n: &&AccessNode| n.parent == parent;
    let child = |n: &&AccessNode| n.parent == e.id.unwrap_or(0);
    let found = match direction {
        0 => at.map(|_| Some(parent).filter(|&p| p != 0)),
        1 => at.and_then(|i| tree.nodes[i + 1..].iter().find(beside)).map(|n| Some(n.id)),
        2 => at.and_then(|i| tree.nodes[..i].iter().rev().find(beside)).map(|n| Some(n.id)),
        3 => tree.nodes.iter().find(child).map(|n| Some(n.id)),
        4 => tree.nodes.iter().rev().find(child).map(|n| Some(n.id)),
        _ => None,
    };
    if let Some(id) = found {
        let other = Element::new(e.hwnd, id);
        *out = element::<SIMPLE>(other).face(FRAGMENT);
        release(other);
    }
    0
}

unsafe extern "system" fn runtime_id(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let e = element::<FRAGMENT>(this);
    *out = null_mut();
    if let Some(id) = e.id {
        // UiaAppendRuntimeId, then our own number.
        let parts = [3, id as u32 as i32, (id >> 32) as u32 as i32];
        let array = SafeArrayCreateVector(VT_I4, 0, parts.len() as u32);
        for (i, part) in parts.iter().enumerate() {
            SafeArrayPutElement(array, &(i as i32), (part as *const i32).cast());
        }
        *out = array;
    }
    0
}

unsafe extern "system" fn bounds(this: *mut c_void, out: *mut UiaRect) -> HRESULT {
    let e = element::<FRAGMENT>(this);
    *out = UiaRect::default();
    if let (Some(tree), Some(n)) = (tree(e.hwnd), e.node()) {
        let mut origin = POINT { x: 0, y: 0 };
        ClientToScreen(e.hwnd, &mut origin);
        let s = f64::from(tree.scale);
        *out = UiaRect {
            left: f64::from(origin.x) + f64::from(n.rect.x) * s,
            top: f64::from(origin.y) + f64::from(n.rect.y) * s,
            width: f64::from(n.rect.w) * s,
            height: f64::from(n.rect.h) * s,
        };
    }
    0
}

unsafe extern "system" fn embedded(_: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    *out = null_mut();
    0
}

unsafe extern "system" fn set_focus(this: *mut c_void) -> HRESULT {
    element::<FRAGMENT>(this).post(Action::Focus)
}

unsafe extern "system" fn root(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let e = element::<FRAGMENT>(this);
    let window = Element::new(e.hwnd, None);
    *out = element::<SIMPLE>(window).face(ROOT);
    release(window);
    0
}

/// Hands out the fragment face of a control.
unsafe fn fragment(hwnd: HWND, id: u64, out: *mut *mut c_void) {
    let other = Element::new(hwnd, Some(id));
    *out = element::<SIMPLE>(other).face(FRAGMENT);
    release(other);
}

unsafe extern "system" fn from_point(this: *mut c_void, x: f64, y: f64, out: *mut *mut c_void) -> HRESULT {
    let e = element::<ROOT>(this);
    *out = null_mut();
    if let Some(tree) = tree(e.hwnd) {
        let mut origin = POINT { x: 0, y: 0 };
        ClientToScreen(e.hwnd, &mut origin);
        let s = f64::from(tree.scale);
        let (x, y) = (((x - f64::from(origin.x)) / s) as f32, ((y - f64::from(origin.y)) / s) as f32);
        if let Some(n) = tree.nodes.iter().rev().find(|n| n.rect.contains(x, y)) {
            fragment(e.hwnd, n.id, out);
        }
    }
    0
}

unsafe extern "system" fn focus(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let e = element::<ROOT>(this);
    *out = null_mut();
    if let Some(n) = tree(e.hwnd).as_ref().and_then(|t| t.nodes.iter().find(|n| n.focused)) {
        fragment(e.hwnd, n.id, out);
    }
    0
}

unsafe extern "system" fn invoke(this: *mut c_void) -> HRESULT {
    element::<INVOKE>(this).post(Action::Invoke)
}

unsafe extern "system" fn toggle(this: *mut c_void) -> HRESULT {
    element::<TOGGLE>(this).post(Action::Invoke)
}

unsafe extern "system" fn toggle_state(this: *mut c_void, out: *mut i32) -> HRESULT {
    let on = element::<TOGGLE>(this).node().and_then(|n| n.checked);
    *out = i32::from(on == Some(true));
    0
}

unsafe extern "system" fn set_value(this: *mut c_void, value: *const u16) -> HRESULT {
    element::<VALUE>(this).post(Action::SetValue(wide(value)))
}

unsafe extern "system" fn get_value(this: *mut c_void, out: *mut *mut u16) -> HRESULT {
    let value = element::<VALUE>(this).node().and_then(|n| n.value);
    *out = bstr(value.as_deref().unwrap_or(""));
    0
}

unsafe extern "system" fn read_only(this: *mut c_void, out: *mut i32) -> HRESULT {
    let writable = element::<VALUE>(this)
        .node()
        .is_some_and(|n| matches!(n.role, Role::TextField | Role::Slider) && !n.disabled);
    *out = i32::from(!writable);
    0
}

unsafe extern "system" fn select(this: *mut c_void) -> HRESULT {
    element::<SELECTION>(this).post(Action::Invoke)
}

unsafe extern "system" fn nothing(_: *mut c_void) -> HRESULT {
    0
}

unsafe extern "system" fn is_selected(this: *mut c_void, out: *mut i32) -> HRESULT {
    let on = element::<SELECTION>(this).node().is_some_and(|n| n.checked.unwrap_or(n.selected));
    *out = i32::from(on);
    0
}

unsafe extern "system" fn container(_: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    *out = null_mut();
    0
}

fn set_open(e: &Element, open: bool) -> HRESULT {
    match e.node().and_then(|n| n.expanded) {
        Some(now) if now != open => e.post(Action::Invoke),
        _ => 0,
    }
}

unsafe extern "system" fn expand(this: *mut c_void) -> HRESULT {
    set_open(element::<EXPAND>(this), true)
}

unsafe extern "system" fn collapse(this: *mut c_void) -> HRESULT {
    set_open(element::<EXPAND>(this), false)
}

unsafe extern "system" fn expand_state(this: *mut c_void, out: *mut i32) -> HRESULT {
    let open = element::<EXPAND>(this).node().and_then(|n| n.expanded);
    *out = i32::from(open == Some(true));
    0
}

