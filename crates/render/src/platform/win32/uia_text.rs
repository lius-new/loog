//! UI Automation's text pattern: a control's text as screen readers go through
//! it. The text is that of the snapshot; ranges count in its bytes.

use super::ffi::*;
use super::uia::{self, Out, UiaRect, Unknown, Variant};
use crate::access::{AccessText, Action};
use crate::access_text::{around, starts, step, Unit};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

const PROVIDER: GUID = guid(0x3589c92c_63f3_4367_99bb_ada653b77cf2);
const RANGE: GUID = guid(0x5347ad7b_c355_46f8_aff5_909033582f63);

const VT_R8: u16 = 5;
const VT_UNKNOWN: u16 = 13;

#[link(name = "uiautomationcore")]
extern "system" {
    fn UiaGetReservedNotSupportedValue(out: *mut *mut c_void) -> HRESULT;
}

#[link(name = "oleaut32")]
extern "system" {
    fn SafeArrayCreateVector(kind: u16, lower: i32, count: u32) -> *mut c_void;
    fn SafeArrayPutElement(array: *mut c_void, index: *const i32, value: *const c_void) -> HRESULT;
}

/// The provider of a control's text, or one range of it. Each has a single
/// interface, so a pointer to it is a pointer to the object.
#[repr(C)]
struct Object<T: 'static> {
    table: &'static T,
    references: AtomicU32,
    hwnd: HWND,
    id: u64,
    /// The ends of a range.
    start: Cell<usize>,
    end: Cell<usize>,
}

impl<T> Object<T> {
    fn new(table: &'static T, hwnd: HWND, id: u64, start: usize, end: usize) -> *mut c_void {
        let object = Object { table, references: AtomicU32::new(1), hwnd, id, start: Cell::new(start), end: Cell::new(end) };
        Box::into_raw(Box::new(object)).cast()
    }

    unsafe fn of<'a>(this: *mut c_void) -> &'a Self {
        &*(this as *const Self)
    }

    fn text(&self) -> Option<Arc<AccessText>> {
        uia::node(self.hwnd, self.id)?.text
    }
}

type Provider = Object<ProviderTable>;
type Range = Object<RangeTable>;

fn range(hwnd: HWND, id: u64, start: usize, end: usize) -> *mut c_void {
    Object::new(&RANGE_TABLE, hwnd, id, start, end)
}

/// The text pattern of the control `id`, holding one reference.
pub(super) fn provider(hwnd: HWND, id: u64) -> *mut c_void {
    Object::new(&PROVIDER_TABLE, hwnd, id, 0, 0)
}

/// A place brought inside the text, on a character boundary.
fn within(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Both ends of a range, in order, as they stand in the text now.
fn ends(r: &Range, text: &str) -> (usize, usize) {
    let (a, b) = (within(text, r.start.get()), within(text, r.end.get()));
    (a, b.max(a))
}

/// `TextUnit`; a format is as long as a word here, a page as the whole.
fn unit(value: i32) -> Unit {
    match value {
        0 => Unit::Character,
        1 | 2 => Unit::Word,
        3 | 4 => Unit::Line,
        _ => Unit::Document,
    }
}

unsafe fn one(object: *mut c_void) -> *mut c_void {
    let array = SafeArrayCreateVector(VT_UNKNOWN, 0, 1);
    // The array takes a reference of its own.
    SafeArrayPutElement(array, &0, object);
    release::<RangeTable>(object);
    array
}

unsafe extern "system" fn query<T: 'static, const IS_RANGE: bool>(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let wanted = if IS_RANGE { &RANGE } else { &PROVIDER };
    let same = |a: &GUID, b: &GUID| (a.0, a.1, a.2, a.3) == (b.0, b.1, b.2, b.3);
    if same(&*iid, &uia::IID_UNKNOWN) || same(&*iid, wanted) {
        add_ref::<T>(this);
        *out = this;
        0
    } else {
        *out = null_mut();
        uia::E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref<T: 'static>(this: *mut c_void) -> u32 {
    Object::<T>::of(this).references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release<T: 'static>(this: *mut c_void) -> u32 {
    let left = Object::<T>::of(this).references.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut Object<T>));
    }
    left
}

// ---- the provider ---------------------------------------------------------

#[repr(C)]
struct ProviderTable {
    unknown: Unknown,
    selection: Out<*mut c_void>,
    visible: Out<*mut c_void>,
    from_child: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT,
    from_point: unsafe extern "system" fn(*mut c_void, *const [f64; 2], *mut *mut c_void) -> HRESULT,
    document: Out<*mut c_void>,
    supported: Out<i32>,
}

static PROVIDER_TABLE: ProviderTable = ProviderTable {
    unknown: Unknown { query: query::<ProviderTable, false>, add_ref: add_ref::<ProviderTable>, release: release::<ProviderTable> },
    selection,
    visible,
    from_child,
    from_point,
    document,
    supported,
};

unsafe extern "system" fn selection(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let p = Provider::of(this);
    let Some(text) = p.text() else { return uia::E_NOT_AVAILABLE };
    let (a, b) = (text.anchor.min(text.caret), text.anchor.max(text.caret));
    *out = one(range(p.hwnd, p.id, a, b));
    0
}

unsafe extern "system" fn visible(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let p = Provider::of(this);
    let Some(text) = p.text() else { return uia::E_NOT_AVAILABLE };
    let start = text.lines.first().map_or(0, |l| l.0);
    let end = text.lines.last().map_or(text.text.len(), |l| around(&text.text, within(&text.text, l.0), Unit::Line).1);
    *out = one(range(p.hwnd, p.id, start, end));
    0
}

unsafe extern "system" fn from_child(_: *mut c_void, _: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    *out = null_mut();
    0
}

unsafe extern "system" fn from_point(this: *mut c_void, point: *const [f64; 2], out: *mut *mut c_void) -> HRESULT {
    let p = Provider::of(this);
    let Some(text) = p.text() else { return uia::E_NOT_AVAILABLE };
    let [x, y] = *point;
    let (_, y) = uia::to_window(p.hwnd, x, y);
    let line = text.lines.iter().rev().find(|(_, r)| y >= r.y).or(text.lines.first());
    let at = line.map_or(0, |l| l.0);
    *out = range(p.hwnd, p.id, at, at);
    0
}

unsafe extern "system" fn document(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let p = Provider::of(this);
    let Some(text) = p.text() else { return uia::E_NOT_AVAILABLE };
    *out = range(p.hwnd, p.id, 0, text.text.len());
    0
}

unsafe extern "system" fn supported(_: *mut c_void, out: *mut i32) -> HRESULT {
    // SupportedTextSelection_Single
    *out = 1;
    0
}

// ---- a range --------------------------------------------------------------

#[repr(C)]
struct RangeTable {
    unknown: Unknown,
    duplicate: Out<*mut c_void>,
    compare: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i32) -> HRESULT,
    compare_ends: unsafe extern "system" fn(*mut c_void, i32, *mut c_void, i32, *mut i32) -> HRESULT,
    expand: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    find_attribute: unsafe extern "system" fn(*mut c_void, i32, *const Variant, i32, *mut *mut c_void) -> HRESULT,
    find_text: unsafe extern "system" fn(*mut c_void, *const u16, i32, i32, *mut *mut c_void) -> HRESULT,
    attribute: unsafe extern "system" fn(*mut c_void, i32, *mut Variant) -> HRESULT,
    rectangles: Out<*mut c_void>,
    enclosing: Out<*mut c_void>,
    get_text: unsafe extern "system" fn(*mut c_void, i32, *mut *mut u16) -> HRESULT,
    move_by: unsafe extern "system" fn(*mut c_void, i32, i32, *mut i32) -> HRESULT,
    move_end: unsafe extern "system" fn(*mut c_void, i32, i32, i32, *mut i32) -> HRESULT,
    move_to: unsafe extern "system" fn(*mut c_void, i32, *mut c_void, i32) -> HRESULT,
    select: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    add: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    remove: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    scroll: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    children: Out<*mut c_void>,
}

static RANGE_TABLE: RangeTable = RangeTable {
    unknown: Unknown { query: query::<RangeTable, true>, add_ref: add_ref::<RangeTable>, release: release::<RangeTable> },
    duplicate,
    compare,
    compare_ends,
    expand,
    find_attribute,
    find_text,
    attribute,
    rectangles,
    enclosing,
    get_text,
    move_by,
    move_end,
    move_to,
    select,
    add: nothing,
    remove: nothing,
    scroll,
    children,
};

unsafe extern "system" fn duplicate(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let r = Range::of(this);
    *out = range(r.hwnd, r.id, r.start.get(), r.end.get());
    0
}

unsafe extern "system" fn compare(this: *mut c_void, other: *mut c_void, out: *mut i32) -> HRESULT {
    let (a, b) = (Range::of(this), Range::of(other));
    *out = i32::from((a.id, a.start.get(), a.end.get()) == (b.id, b.start.get(), b.end.get()));
    0
}

/// `TextPatternRangeEndpoint`: 0 is the start.
fn end_of(r: &Range, which: i32) -> &Cell<usize> {
    if which == 0 {
        &r.start
    } else {
        &r.end
    }
}

unsafe extern "system" fn compare_ends(this: *mut c_void, mine: i32, other: *mut c_void, theirs: i32, out: *mut i32) -> HRESULT {
    let (a, b) = (end_of(Range::of(this), mine).get(), end_of(Range::of(other), theirs).get());
    *out = a.cmp(&b) as i32;
    0
}

unsafe extern "system" fn expand(this: *mut c_void, by: i32) -> HRESULT {
    let r = Range::of(this);
    let Some(text) = r.text() else { return uia::E_NOT_AVAILABLE };
    let (a, b) = around(&text.text, within(&text.text, r.start.get()), unit(by));
    r.start.set(a);
    r.end.set(b);
    0
}

unsafe extern "system" fn find_attribute(_: *mut c_void, _: i32, _: *const Variant, _: i32, out: *mut *mut c_void) -> HRESULT {
    *out = null_mut();
    0
}

unsafe extern "system" fn find_text(this: *mut c_void, wanted: *const u16, backward: i32, any_case: i32, out: *mut *mut c_void) -> HRESULT {
    *out = null_mut();
    let r = Range::of(this);
    let Some(text) = r.text() else { return uia::E_NOT_AVAILABLE };
    let wanted = uia::wide(wanted);
    if wanted.is_empty() {
        return 0;
    }
    let (a, b) = ends(r, &text.text);
    let fold = |s: &str| if any_case != 0 { s.to_ascii_lowercase() } else { s.to_owned() };
    let (hay, needle) = (fold(&text.text[a..b]), fold(&wanted));
    let at = if backward != 0 { hay.rfind(&needle) } else { hay.find(&needle) };
    if let Some(at) = at {
        *out = range(r.hwnd, r.id, a + at, a + at + needle.len());
    }
    0
}

unsafe extern "system" fn attribute(_: *mut c_void, _: i32, out: *mut Variant) -> HRESULT {
    let mut unsupported = null_mut();
    UiaGetReservedNotSupportedValue(&mut unsupported);
    out.write(Variant { kind: VT_UNKNOWN, reserved: [0; 3], data: [unsupported as u64, 0] });
    0
}

unsafe extern "system" fn rectangles(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let r = Range::of(this);
    let Some(text) = r.text() else { return uia::E_NOT_AVAILABLE };
    let (a, b) = ends(r, &text.text);
    // Whole lines: where in a line a range starts is not known here.
    let lines: Vec<UiaRect> = text
        .lines
        .iter()
        .filter(|(start, _)| {
            let (start, end) = around(&text.text, within(&text.text, *start), Unit::Line);
            start < b.max(a + 1) && end > a
        })
        .map(|(_, rect)| uia::on_screen(r.hwnd, *rect))
        .collect();
    let array = SafeArrayCreateVector(VT_R8, 0, lines.len() as u32 * 4);
    for (i, value) in lines.iter().flat_map(|r| r.parts()).enumerate() {
        SafeArrayPutElement(array, &(i as i32), (&value as *const f64).cast());
    }
    *out = array;
    0
}

unsafe extern "system" fn enclosing(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let r = Range::of(this);
    *out = uia::simple(r.hwnd, r.id);
    0
}

unsafe extern "system" fn get_text(this: *mut c_void, most: i32, out: *mut *mut u16) -> HRESULT {
    let r = Range::of(this);
    let Some(text) = r.text() else { return uia::E_NOT_AVAILABLE };
    let (a, b) = ends(r, &text.text);
    let part = &text.text[a..b];
    let part = match usize::try_from(most) {
        Ok(most) => part.char_indices().nth(most).map_or(part, |(at, _)| &part[..at]),
        // -1: all of it.
        Err(_) => part,
    };
    *out = uia::bstr(part);
    0
}

unsafe extern "system" fn move_by(this: *mut c_void, by: i32, count: i32, out: *mut i32) -> HRESULT {
    let r = Range::of(this);
    let Some(text) = r.text() else { return uia::E_NOT_AVAILABLE };
    let (a, b) = ends(r, &text.text);
    let start = around(&text.text, a, unit(by)).0;
    // It never moves past the start of the last unit.
    let last = starts(&text.text, unit(by)).iter().rev().nth(1).copied().unwrap_or(0);
    let (mut at, mut moved) = step(&text.text, start, unit(by), count);
    if at > last {
        moved -= 1;
        at = last;
    }
    let moved = moved.max(if count < 0 { count } else { 0 });
    if a == b {
        r.start.set(at);
        r.end.set(at);
    } else {
        let (start, end) = around(&text.text, at, unit(by));
        r.start.set(start);
        r.end.set(end);
    }
    *out = moved;
    0
}

unsafe extern "system" fn move_end(this: *mut c_void, which: i32, by: i32, count: i32, out: *mut i32) -> HRESULT {
    let r = Range::of(this);
    let Some(text) = r.text() else { return uia::E_NOT_AVAILABLE };
    let (at, moved) = step(&text.text, within(&text.text, end_of(r, which).get()), unit(by), count);
    end_of(r, which).set(at);
    // One end pushed past the other takes it along.
    if r.start.get() > r.end.get() {
        end_of(r, 1 - which).set(at);
    }
    *out = moved;
    0
}

unsafe extern "system" fn move_to(this: *mut c_void, mine: i32, other: *mut c_void, theirs: i32) -> HRESULT {
    let r = Range::of(this);
    let at = end_of(Range::of(other), theirs).get();
    end_of(r, mine).set(at);
    if r.start.get() > r.end.get() {
        end_of(r, 1 - mine).set(at);
    }
    0
}

unsafe extern "system" fn select(this: *mut c_void) -> HRESULT {
    let r = Range::of(this);
    uia::post(r.hwnd, r.id, Action::Select { anchor: r.start.get(), caret: r.end.get() })
}

unsafe extern "system" fn nothing(_: *mut c_void) -> HRESULT {
    0
}

unsafe extern "system" fn scroll(this: *mut c_void, _: i32) -> HRESULT {
    // Putting the caret there brings it into view.
    let r = Range::of(this);
    uia::post(r.hwnd, r.id, Action::Select { anchor: r.start.get(), caret: r.start.get() })
}

unsafe extern "system" fn children(_: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    *out = SafeArrayCreateVector(VT_UNKNOWN, 0, 0);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::{AccessNode, Role};
    use crate::Rect;

    /// Goes through the tables as UI Automation does, on a snapshot with no
    /// window behind it.
    #[test]
    fn a_range_is_read_and_moved_through_its_table() {
        let hwnd: HWND = null_mut();
        let text = AccessText {
            text: "one two\nthree\n".to_owned(),
            anchor: 4,
            caret: 7,
            lines: vec![(0, Rect::new(0.0, 0.0, 10.0, 10.0)), (8, Rect::new(0.0, 10.0, 10.0, 10.0))],
        };
        let node = AccessNode {
            id: 7,
            role: Role::Document,
            name: "a".to_owned(),
            value: None,
            checked: None,
            expanded: None,
            selected: false,
            disabled: false,
            focused: true,
            rect: Rect::new(0.0, 0.0, 10.0, 20.0),
            parent: 0,
            range: None,
            text: Some(Arc::new(text)),
        };
        uia::publish(hwnd, vec![node], 1.0);
        unsafe {
            let provider = provider(hwnd, 7);
            let p = &*Provider::of(provider).table;
            let mut range = null_mut();
            assert_eq!((p.document)(provider, &mut range), 0);
            let t = &*Range::of(range).table;
            let read = |range: *mut c_void| {
                let mut words = null_mut();
                assert_eq!((t.get_text)(range, -1, &mut words), 0);
                uia::wide(words)
            };
            assert_eq!(read(range), "one two\nthree\n");
            assert_eq!((t.expand)(range, 3), 0);
            assert_eq!(read(range), "one two\n");
            let mut moved = 0;
            assert_eq!((t.move_by)(range, 3, 1, &mut moved), 0);
            assert_eq!((moved, read(range)), (1, "three\n".to_owned()));
            let mut array = null_mut();
            assert_eq!((t.rectangles)(range, &mut array), 0);
            assert_eq!((p.selection)(provider, &mut array), 0);
            assert!(!array.is_null());
            (t.unknown.release)(range);
            (p.unknown.release)(provider);
        }
        uia::forget(hwnd);
    }
}
