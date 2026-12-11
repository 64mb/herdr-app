//! A macOS browser hosted as a GPUI element, below any overlays painted above it.

use gpui::{App, NativeView, Window};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
use std::ptr::NonNull;

pub fn new(window: &mut Window, cx: &mut App, url: &str) -> Option<NativeView> {
    if cx.is_test() { return None; }
    let mtm = MainThreadMarker::new()?;
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
    // SAFETY: this is a live, unattached NSView created on the main thread
    unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
        let webview = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config);
        let view = NativeView::new(NonNull::from(&*webview).cast(), window, cx).ok()?;
        view.reserve_action::<herdr_shell::action::ShellAction>();
        view.reserve_action::<crate::keys::CommandBinding>();
        view.reserve_action::<crate::macos::Quit>();
        view.reserve_action::<crate::macos::Hide>();
        view.reserve_action::<crate::macos::HideOthers>();
        view.reserve_action::<crate::macos::ShowAll>();
        view.reserve_action::<crate::macos::Settings>();
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
            let request = NSURLRequest::requestWithURL(&url);
            let _ = webview.loadRequest(&request);
        }
        Some(view)
    }
}
