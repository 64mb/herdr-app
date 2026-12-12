//! A macOS browser hosted as a GPUI element, below any overlays painted above it.

use gpui::{App, NativeView, Window};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSControlTextEditingDelegate, NSTextField, NSTextFieldDelegate, NSTextMovement,
    NSTextMovementUserInfoKey, NSView,
};
use objc2_foundation::{
    NSDictionary, NSKeyValueObservingOptions, NSNotification, NSNumber,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
    NSURL, NSURLRequest,
};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{self, NonNull};

thread_local! {
    static WEBVIEWS: RefCell<HashMap<String, Weak<WKWebView>>> = RefCell::default();
}

/// Returns the live browser for this ID on the calling thread.
pub fn lookup(id: &str) -> Option<Retained<WKWebView>> {
    WEBVIEWS.with_borrow_mut(|views| {
        let view = views.get(id)?.load();
        if view.is_none() {
            views.remove(id);
        }
        view
    })
}

mod automation;
pub use automation::command;

const OBSERVED_KEYS: [&str; 3] = ["URL", "canGoBack", "canGoForward"];

struct BrowserControls {
    webview: Retained<WKWebView>,
    back: Retained<NSButton>,
    forward: Retained<NSButton>,
    reload: Retained<NSButton>,
    address: Retained<NSTextField>,
    observing: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "HerdrBrowserView"]
    #[ivars = BrowserControls]
    struct BrowserView;

    impl BrowserView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            self.window().is_some_and(|window| {
                window.makeFirstResponder(Some(&self.ivars().webview))
            })
        }

        #[unsafe(method(setFrame:))]
        fn set_frame(&self, frame: NSRect) {
            let _: () = unsafe { msg_send![super(self), setFrame: frame] };
            self.layout_controls();
        }

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observed_change(
            &self,
            _key: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&NSDictionary>,
            _context: *mut c_void,
        ) {
            self.sync_navigation();
        }
    }

    unsafe impl NSObjectProtocol for BrowserView {}

    unsafe impl NSControlTextEditingDelegate for BrowserView {
        #[unsafe(method(controlTextDidEndEditing:))]
        fn control_text_did_end_editing(&self, notification: &NSNotification) {
            let movement = notification.userInfo().and_then(|info| {
                info.objectForKey(unsafe { NSTextMovementUserInfoKey }.as_ref())?
                    .downcast::<NSNumber>()
                    .ok()
            });
            if movement.is_some_and(|value| value.integerValue() == NSTextMovement::Return.0) {
                let text = self.ivars().address.stringValue().to_string();
                if let Some(url) = address_url(&text) {
                    load(&self.ivars().webview, &url);
                }
            }
            self.sync_address();
        }
    }

    unsafe impl NSTextFieldDelegate for BrowserView {}
);

impl BrowserView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let frame = NSRect::default();
        let config = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            config
        };
        let webview = unsafe {
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config)
        };
        let button = |title: &str, tooltip: &str, action: Sel| {
            // the action is a standard [WKWebView] navigation selector taking the sender
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(webview.as_ref()),
                    Some(action),
                    mtm,
                )
            };
            button.setToolTip(Some(&NSString::from_str(tooltip)));
            button
        };
        let address = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
        address.setPlaceholderString(Some(&NSString::from_str("Address")));
        let ivars = BrowserControls {
            back: button("←", "Back", sel!(goBack:)),
            forward: button("→", "Forward", sel!(goForward:)),
            reload: button("↻", "Reload", sel!(reload:)),
            webview,
            address,
            observing: Cell::new(false),
        };
        let view: Retained<Self> =
            unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: frame] };
        let controls = view.ivars();
        view.addSubview(&controls.webview);
        view.addSubview(&controls.back);
        view.addSubview(&controls.forward);
        view.addSubview(&controls.reload);
        view.addSubview(&controls.address);

        // the container owns the controls and unregisters its observation before releasing them
        unsafe {
            controls
                .address
                .setDelegate(Some(ProtocolObject::from_ref(&*view)));
            for key in OBSERVED_KEYS {
                controls.webview.addObserver_forKeyPath_options_context(
                    &view,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::New,
                    ptr::null_mut(),
                );
            }
        }
        controls.observing.set(true);
        view.sync_navigation();
        view
    }

    fn layout_controls(&self) {
        let controls = self.ivars();
        let bounds = self.bounds();
        let rect = |x, y, w, h| {
            NSRect::new(
                NSPoint::new(bounds.origin.x + x, bounds.origin.y + y),
                NSSize::new(w, h),
            )
        };
        let width = bounds.size.width;
        let height = bounds.size.height;
        let toolbar_height = 36.0_f64.min(height);
        let page_height = height - toolbar_height;
        controls
            .webview
            .setFrame(rect(0.0, 0.0, width, page_height));
        let button_width = 34.0_f64.min(width / 4.0);
        let control_height = 24.0_f64.min(toolbar_height);
        let y = page_height + (toolbar_height - control_height) / 2.0;
        for (i, button) in [&controls.back, &controls.forward, &controls.reload]
            .into_iter()
            .enumerate()
        {
            button.setFrame(rect(
                i as f64 * button_width,
                y,
                button_width,
                control_height,
            ));
        }
        let address_x = 3.0 * button_width;
        controls.address.setFrame(rect(
            address_x,
            y,
            (width - address_x - 6.0).max(0.0),
            control_height,
        ));
    }

    fn sync_navigation(&self) {
        let controls = self.ivars();
        unsafe {
            controls.back.setEnabled(controls.webview.canGoBack());
            controls.forward.setEnabled(controls.webview.canGoForward());
        }
        // do not replace the field editor contents while the user is typing
        if controls.address.currentEditor().is_none() {
            self.sync_address();
        }
    }

    fn sync_address(&self) {
        let controls = self.ivars();
        let url = unsafe { controls.webview.URL() }.and_then(|url| url.absoluteString());
        controls
            .address
            .setStringValue(&url.unwrap_or_else(|| NSString::from_str("")));
    }
}

impl Drop for BrowserView {
    fn drop(&mut self) {
        if self.ivars().observing.get() {
            for key in OBSERVED_KEYS {
                unsafe {
                    self.ivars().webview.removeObserver_forKeyPath_context(
                        self,
                        &NSString::from_str(key),
                        ptr::null_mut(),
                    );
                }
            }
        }
    }
}

fn address_url(text: &str) -> Option<Retained<NSURL>> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    let text = if text.contains("://") || text.starts_with("about:") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    let url = NSURL::URLWithString(&NSString::from_str(&text))?;
    match url.scheme()?.to_string().to_ascii_lowercase().as_str() {
        "http" | "https" if url.host().is_some_and(|host| !host.is_empty()) => Some(url),
        "about" => Some(url),
        _ => None,
    }
}

fn load(webview: &WKWebView, url: &NSURL) {
    let request = NSURLRequest::requestWithURL(url);
    let _ = unsafe { webview.loadRequest(&request) };
}

pub fn new(window: &mut Window, cx: &mut App, url: &str, id: &str) -> Option<NativeView> {
    if cx.is_test() {
        return None;
    }
    let mtm = MainThreadMarker::new()?;
    let browser = BrowserView::new(mtm);
    // the browser is a live, unattached [NSView] created on the main thread
    let view = unsafe { NativeView::new(NonNull::from(&*browser).cast(), window, cx) }.ok()?;
    view.reserve_action::<herdr_shell::action::ShellAction>();
    view.reserve_action::<crate::keys::CommandBinding>();
    view.reserve_action::<crate::macos::Quit>();
    view.reserve_action::<crate::macos::Hide>();
    view.reserve_action::<crate::macos::HideOthers>();
    view.reserve_action::<crate::macos::ShowAll>();
    view.reserve_action::<crate::macos::Settings>();
    let webview = &browser.ivars().webview;
    WEBVIEWS.with_borrow_mut(|views| {
        views.retain(|_, view| view.load().is_some());
        views.insert(id.to_owned(), Weak::new(webview));
    });
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        load(webview, &url);
    }
    Some(view)
}
