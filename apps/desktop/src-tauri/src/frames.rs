//! Profile-coloured frames around Claude windows (macOS).
//!
//! Claude itself is never touched: a background thread reads window positions
//! with `CGWindowListCopyWindowInfo` (no Screen Recording or Accessibility
//! permission needed) and the main thread draws a click-through, transparent
//! window with a coloured border and a name tag directly above each profile's
//! front window. See docs/recolouring.md.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cpm_core::{FrameTarget, SystemPlatform};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSScreen, NSTextField, NSWindow,
    NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_core_foundation::{CFArray, CFDictionary, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use tauri::AppHandle;

use crate::backend::Backend;

const TICK: Duration = Duration::from_millis(100);
const TARGETS_EVERY: Duration = Duration::from_secs(2);
const BORDER: f64 = 4.0;
const RADIUS: f64 = 12.0;

/// Set to refresh the target list on the next tick (after a setting change).
pub static REFRESH: AtomicBool = AtomicBool::new(false);

/// What the main thread should show: one frame per Claude process.
#[derive(Clone, PartialEq)]
struct Frame {
    window: isize,
    rect: CGRect,
    color: String,
    label: String,
}

pub fn start(app: AppHandle, backend: Arc<Backend<SystemPlatform>>) {
    std::thread::spawn(move || {
        let mut targets: Vec<FrameTarget> = Vec::new();
        let mut last = Instant::now() - TARGETS_EVERY;
        let mut sent: HashMap<u32, Frame> = HashMap::new();
        loop {
            if last.elapsed() >= TARGETS_EVERY || REFRESH.swap(false, Ordering::Relaxed) {
                targets = backend.frame_targets();
                last = Instant::now();
            }
            let (frames, ordered) = locate(&targets);
            // Only wake the main thread when something moved or Claude was
            // raised above its frame; idle ticks cost almost nothing.
            if frames != sent || !ordered {
                sent = frames.clone();
                let _ = app.run_on_main_thread(move || apply(frames));
            }
            std::thread::sleep(TICK);
        }
    });
}

/// Front window of each target process, in CoreGraphics (top-left)
/// coordinates, and whether every frame already sits directly above its window.
fn locate(targets: &[FrameTarget]) -> (HashMap<u32, Frame>, bool) {
    let mut out = HashMap::new();
    let mut ordered = true;
    if targets.is_empty() {
        return (out, ordered);
    }
    let me = i64::from(std::process::id());
    let opts = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(opts, 0) else {
        return (out, ordered);
    };
    // CFArray/CFDictionary are toll-free bridged to their Foundation types.
    let list: &NSArray<NSDictionary<NSString, AnyObject>> =
        unsafe { &*(&*list as *const CFArray as *const NSArray<_>) };
    let key = |k: &objc2_core_foundation::CFString| -> &NSString {
        unsafe { &*(k as *const _ as *const NSString) }
    };
    let num = |d: &NSDictionary<NSString, AnyObject>, k| {
        d.objectForKey(key(k))
            .and_then(|v| v.downcast::<NSNumber>().ok())
            .map(|n| n.as_i64())
    };
    // The list is front to back, so the first large normal window wins.
    let mut above: Option<i64> = None; // owner of the previous window
    for w in list.iter() {
        let prev = above.take();
        let Some(pid) = num(&w, unsafe { kCGWindowOwnerPID }) else {
            continue;
        };
        above = Some(pid);
        let Some(t) = targets.iter().find(|t| i64::from(t.pid) == pid) else {
            continue;
        };
        if out.contains_key(&t.pid) || num(&w, unsafe { kCGWindowLayer }) != Some(0) {
            continue;
        }
        let Some(bounds) = w.objectForKey(key(unsafe { kCGWindowBounds })) else {
            continue;
        };
        let mut rect = CGRect::default();
        let dict = unsafe { &*(&*bounds as *const AnyObject as *const CFDictionary) };
        if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(dict), &mut rect) }
            || rect.size.width < 300.0
            || rect.size.height < 200.0
        {
            continue;
        }
        let Some(window) = num(&w, unsafe { kCGWindowNumber }) else {
            continue;
        };
        if prev != Some(me) {
            ordered = false;
        }
        out.insert(
            t.pid,
            Frame {
                window: window as isize,
                rect,
                color: t.color.clone(),
                label: t.label.clone(),
            },
        );
    }
    (out, ordered)
}

struct Overlay {
    window: Retained<NSWindow>,
    tag: Retained<NSTextField>,
    shown: Option<Frame>,
}

thread_local! {
    static OVERLAYS: RefCell<HashMap<u32, Overlay>> = RefCell::new(HashMap::new());
}

fn apply(frames: HashMap<u32, Frame>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let screen_h = NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame().size.height)
        .unwrap_or(0.0);
    OVERLAYS.with_borrow_mut(|overlays| {
        overlays.retain(|pid, o| {
            let keep = frames.contains_key(pid);
            if !keep {
                o.window.orderOut(None);
            }
            keep
        });
        for (pid, f) in frames {
            let o = overlays.entry(pid).or_insert_with(|| new_overlay(mtm));
            if o.shown.as_ref() != Some(&f) {
                style(o, &f);
                // AppKit's origin is the bottom-left of the primary screen.
                let r = f.rect;
                let y = screen_h - r.origin.y - r.size.height;
                o.window
                    .setFrame_display(CGRect::new(CGPoint::new(r.origin.x, y), r.size), true);
                o.shown = Some(f.clone());
            }
            // Sit directly above the Claude window, not above everything:
            // clicking Claude raises it, so re-order every tick.
            o.window
                .orderWindow_relativeTo(NSWindowOrderingMode::Above, f.window);
        }
    });
}

fn new_overlay(mtm: MainThreadMarker) -> Overlay {
    let zero = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0));
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            zero,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(false);
    window.setIgnoresMouseEvents(true);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    let view = window
        .contentView()
        .expect("borderless window has a content view");
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        layer.setBorderWidth(BORDER);
        layer.setCornerRadius(RADIUS);
    }
    let tag = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    tag.setFont(Some(&NSFont::boldSystemFontOfSize(11.0)));
    tag.setTextColor(Some(&NSColor::whiteColor()));
    tag.setDrawsBackground(true);
    tag.setWantsLayer(true);
    if let Some(layer) = tag.layer() {
        layer.setCornerRadius(5.0);
        layer.setMasksToBounds(true);
    }
    view.addSubview(&tag);
    Overlay {
        window,
        tag,
        shown: None,
    }
}

fn style(o: &Overlay, f: &Frame) {
    let color = rgb(&f.color);
    if o.shown.as_ref().map(|s| (&s.color, &s.label)) != Some((&f.color, &f.label)) {
        if let Some(layer) = o.window.contentView().and_then(|v| v.layer()) {
            layer.setBorderColor(Some(&color.CGColor()));
        }
        o.tag.setBackgroundColor(Some(&color));
        o.tag
            .setStringValue(&NSString::from_str(&format!("  {}  ", f.label)));
        o.tag.sizeToFit();
    }
    // Name tag centred at the top, over the title bar.
    let size = o.tag.frame().size;
    let x = ((f.rect.size.width - size.width) / 2.0).round();
    let y = f.rect.size.height - size.height - 7.0;
    o.tag.setFrameOrigin(CGPoint::new(x, y));
}

fn rgb(hex: &str) -> Retained<NSColor> {
    let v = u32::from_str_radix(hex, 16).unwrap_or(0x8b8f96);
    let c = |shift: u32| f64::from((v >> shift) & 0xff) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(c(16), c(8), c(0), 1.0)
}
