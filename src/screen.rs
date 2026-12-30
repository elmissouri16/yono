//! The text of the window in front, through macOS's accessibility interface, so that the engine can listen for the
//! names in it. It is kept in memory for one take, and never saved or logged.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::Once;
use std::time::{Duration, Instant};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSNumber, NSString};

/// Reading stops here with what it has: the user is already speaking.
const PATIENCE: Duration = Duration::from_millis(700);
/// The longest wait for one answer of an app that hangs, in seconds.
const ANSWER: f32 = 0.2;
/// Parts of a window to look at, at most.
const PARTS: usize = 6000;
/// Rows to look at on each end of a long list, or it would use up all the parts.
const ROWS: usize = 150;
/// Bytes to keep of a window, and of one part of it.
const ENOUGH: usize = 60_000;
const ENOUGH_OF_ONE: usize = 12_000;
/// How much a name counts by where it was. From 1.8 up, tinyasr also takes two words together: "Pavel Durov".
const TITLE: f32 = 1.8;
const FOCUSED: f32 = 1.5;
const ELSEWHERE: f32 = 1.0;
/// Apps that are all secrets.
const PRIVATE: [&str; 6] =
    ["com.1password", "com.agilebits", "com.bitwarden", "com.apple.Passwords", "com.apple.keychainaccess", "org.keepassxc"];

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> *mut AnyObject;
    fn AXUIElementCreateSystemWide() -> *mut AnyObject;
    fn AXUIElementSetMessagingTimeout(element: *const AnyObject, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(element: *const AnyObject, name: *const c_void, value: *mut *mut AnyObject) -> i32;
    fn AXUIElementSetAttributeValue(element: *const AnyObject, name: *const c_void, value: *const AnyObject) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(
        element: *const AnyObject,
        name: *const c_void,
        parameter: *const AnyObject,
        value: *mut *mut AnyObject,
    ) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> *mut AnyObject;
    fn AXValueGetValue(value: *const AnyObject, kind: u32, out: *mut c_void) -> bool;
    fn CFGetTypeID(object: *const AnyObject) -> usize;
    fn AXValueGetTypeID() -> usize;
    fn AXUIElementCopyMultipleAttributeValues(
        element: *const AnyObject,
        names: *const c_void,
        options: u32,
        values: *mut *mut AnyObject,
    ) -> i32;
}

/// The kind of accessibility value that is a range.
const RANGE: u32 = 4;
/// UTF-16 units to look at on each side of the cursor.
const NEAR: isize = 1000;

/// A CFRange, in UTF-16 units.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Range {
    start: isize,
    length: isize,
}

/// Pieces of text, each with how much its names count.
pub type Seen = Vec<(String, f32)>;

/// What the window in front says. Empty without permission, or in Yono itself.
pub fn read_front() -> Seen {
    autoreleasepool(|_| {
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else { return Seen::new() };
        let id = app.bundleIdentifier().map(|id| id.to_string()).unwrap_or_default();
        let pid = app.processIdentifier();
        if pid == std::process::id() as i32 || PRIVATE.iter().any(|p| id.starts_with(p)) { Seen::new() } else { read(pid) }
    })
}

fn application(pid: i32) -> Option<Retained<AnyObject>> {
    static IMPATIENT: Once = Once::new();
    // SAFETY: the created object is owned here. The time set on the system-wide element counts for every element of
    // this process; set on an app, it wouldn't count for its windows and fields.
    IMPATIENT.call_once(|| unsafe {
        if let Some(all) = Retained::from_raw(AXUIElementCreateSystemWide()) {
            AXUIElementSetMessagingTimeout(&*all, ANSWER);
        }
    });
    // SAFETY: any pid is fine; the result is owned by the caller, or null.
    unsafe { Retained::from_raw(AXUIElementCreateApplication(pid)) }
}

/// What the focused window of an app says, from the outside in.
pub fn read(pid: i32) -> Seen {
    let start = Instant::now();
    let mut seen = Seen::new();
    let Some(app) = application(pid) else { return seen };
    if let Some(field) = get(&app, "AXFocusedUIElement") {
        let field = Part::of(&field);
        if !field.secret {
            seen.extend(field.text.into_iter().map(|t| (t, FOCUSED)));
        }
    }
    let Some(window) = get(&app, "AXFocusedWindow").or_else(|| get(&app, "AXMainWindow")) else { return seen };
    let (mut parts, mut looked, mut bytes) = (VecDeque::from([window]), 0, 0);
    while let Some(element) = parts.pop_front() {
        if looked == PARTS || bytes >= ENOUGH || start.elapsed() > PATIENCE {
            break;
        }
        let part = Part::of(&element);
        if !part.secret {
            for text in part.text {
                bytes += text.len();
                seen.push((text, if looked == 0 { TITLE } else { ELSEWHERE }));
            }
            parts.extend(part.children);
        }
        looked += 1;
    }
    seen
}

/// The app in front, and what its text field says near the cursor. None for passwords, and in Yono itself.
pub fn front_field() -> Option<(i32, String)> {
    if rune::is_headless() {
        // `YONO_FAKE_FIELD`: what it says, for check.sh.
        return Some((0, std::env::var("YONO_FAKE_FIELD").ok()?));
    }
    autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let id = app.bundleIdentifier().map(|id| id.to_string()).unwrap_or_default();
        let pid = app.processIdentifier();
        if pid == std::process::id() as i32 || PRIVATE.iter().any(|p| id.starts_with(p)) {
            return None;
        }
        let (before, after) = around(pid)?;
        Some((pid, before + &after))
    })
}

/// Selects `text` if it is right before the cursor, and says whether it did. Otherwise the cursor stays where it is.
/// None: it can't be told, so better leave everything alone.
pub fn select_before(text: &str) -> Option<bool> {
    autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let app = application(app.processIdentifier())?;
        let Some(field) = get(&app, "AXFocusedUIElement") else { return Some(false) };
        let Some(cursor) = selection(&field).filter(|r| r.length == 0) else { return Some(false) };
        let length = text.encode_utf16().count() as isize;
        let plain = |s: String| s.replace('\u{A0}', " ");
        if cursor.start < length || text_in(&field, Range { start: cursor.start - length, length }).map(plain).as_deref() != Some(text) {
            return Some(false);
        }
        let wanted = Range { start: cursor.start - length, length };
        if !select(&field, wanted) {
            return Some(false);
        }
        // Some apps take a moment, and some say yes and do nothing.
        let becomes = |range: Range| {
            (0..10).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                selection(&field).is_some_and(|r| (r.start, r.length) == (range.start, range.length))
            })
        };
        if becomes(wanted) {
            return Some(true);
        }
        select(&field, cursor);
        becomes(cursor).then_some(false)
    })
}

fn selection(field: &AnyObject) -> Option<Range> {
    let selected = get(field, "AXSelectedTextRange")?;
    let mut range = Range::default();
    // SAFETY: an accessibility value, checked, and room for the range it holds.
    unsafe { CFGetTypeID(&*selected) == AXValueGetTypeID() && AXValueGetValue(&*selected, RANGE, (&raw mut range).cast()) }.then_some(range)
}

fn select(field: &AnyObject, range: Range) -> bool {
    let name = NSString::from_str("AXSelectedTextRange");
    // SAFETY: `range` is what this kind of value holds; `field` is a live accessibility element, and an NSString is a
    // CFString.
    unsafe {
        let Some(range) = Retained::from_raw(AXValueCreate(RANGE, (&raw const range).cast())) else { return false };
        AXUIElementSetAttributeValue(field, (&raw const *name).cast(), &*range) == 0
    }
}

/// The text before and after the cursor, or around what is selected. None where the app doesn't tell, and for passwords.
pub fn around_cursor() -> Option<(String, String)> {
    autoreleasepool(|_| around(NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier()))
}

pub fn around(pid: i32) -> Option<(String, String)> {
    let app = application(pid)?;
    let field = get(&app, "AXFocusedUIElement")?;
    let string = |value: Retained<AnyObject>| value.downcast::<NSString>().ok().map(|s| s.to_string());
    if get(&field, "AXSubrole").and_then(string).as_deref() == Some("AXSecureTextField") {
        return None;
    }
    let range = selection(&field)?;
    let (start, end) = (range.start.max(0), range.start.max(0) + range.length.max(0));
    let length = get(&field, "AXNumberOfCharacters").and_then(|n| n.downcast::<NSNumber>().ok()).map(|n| n.as_isize());
    let near = |from: isize, to: isize| if from < to { text_in(&field, Range { start: from, length: to - from }) } else { Some(String::new()) };
    let asked = length.and_then(|length| Some((near((start - NEAR).max(0), start)?, near(end, length.min(end + NEAR))?)));
    let (before, after) = asked.or_else(|| {
        let all: Vec<u16> = string(get(&field, "AXValue")?)?.encode_utf16().collect();
        let (start, end) = (start as usize, end as usize);
        Some((String::from_utf16_lossy(all.get(..start)?), String::from_utf16_lossy(all.get(end..)?)))
    })?;
    // Web pages write a space at the end of a line this way.
    let plain = |s: String| s.replace('\u{A0}', " ");
    Some((plain(before), plain(after)))
}

fn text_in(field: &AnyObject, range: Range) -> Option<String> {
    let name = NSString::from_str("AXStringForRange");
    let mut value = null_mut();
    // SAFETY: `range` is what this kind of value holds; `field` is a live accessibility element, and an NSString is a
    // CFString. `value` stays null, or is owned by the caller.
    let value = unsafe {
        let range = Retained::from_raw(AXValueCreate(RANGE, (&raw const range).cast()))?;
        AXUIElementCopyParameterizedAttributeValue(field, (&raw const *name).cast(), &*range, &mut value);
        Retained::from_raw(value)
    };
    value?.downcast::<NSString>().ok().map(|s| s.to_string())
}

/// One element of a window.
struct Part {
    text: Vec<String>,
    children: Vec<Retained<AnyObject>>,
    /// A password.
    secret: bool,
}

impl Part {
    fn of(element: &AnyObject) -> Self {
        // One round trip for all of it.
        let names = ["AXSubrole", "AXChildren", "AXTitle", "AXValue"].map(NSString::from_str);
        let names = NSArray::from_retained_slice(&names);
        let mut values = null_mut();
        // SAFETY: `element` is a live accessibility element, and an NSArray of NSStrings is a CFArray of CFStrings.
        unsafe { AXUIElementCopyMultipleAttributeValues(element, (&raw const *names).cast(), 0, &mut values) };
        // SAFETY: untouched and null, or an array owned by the caller.
        let values = unsafe { Retained::from_raw(values) }.and_then(|v| v.downcast::<NSArray>().ok());
        // What the element doesn't have is there as an error value, which is neither text nor a list.
        let value = |i: usize| values.as_ref().filter(|v| i < v.len()).map(|v| v.objectAtIndex(i));
        let string = |i| value(i).and_then(|v| v.downcast::<NSString>().ok()).map(|s| s.to_string());
        let children = value(1).and_then(|v| v.downcast::<NSArray>().ok()).map(|a| ends(&a)).unwrap_or_default();
        let text = [2, 3].into_iter().filter_map(string).filter(|t| !t.trim().is_empty()).map(tail).collect();
        Self { text, children, secret: string(0).as_deref() == Some("AXSecureTextField") }
    }
}

/// All of a short list, and both ends of a long one: chats have the newest last.
fn ends(list: &NSArray) -> Vec<Retained<AnyObject>> {
    let (all, last) = (list.len(), list.len().saturating_sub(ROWS));
    (0..all.min(ROWS)).chain(last.max(ROWS)..all).map(|i| list.objectAtIndex(i)).collect()
}

/// The end of a long text: what was written last, in a terminal or a document.
fn tail(mut text: String) -> String {
    if text.len() > ENOUGH_OF_ONE {
        text.drain(..text.ceil_char_boundary(text.len() - ENOUGH_OF_ONE));
    }
    text
}

fn get(element: &AnyObject, name: &str) -> Option<Retained<AnyObject>> {
    let name = NSString::from_str(name);
    let mut value = null_mut();
    // SAFETY: `element` is a live accessibility element, and an NSString is a CFString.
    unsafe { AXUIElementCopyAttributeValue(element, (&raw const *name).cast(), &mut value) };
    // SAFETY: untouched and null, or owned by the caller.
    NonNull::new(value).and_then(|v| unsafe { Retained::from_raw(v.as_ptr()) })
}
