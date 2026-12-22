//! A macOS browser hosted as a GPUI element, below any overlays painted above it.

use gpui::{App, NativeView, Window};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBezierPath, NSButton, NSColor, NSControlTextEditingDelegate, NSTextField,
    NSTextFieldDelegate, NSTextMovement, NSTextMovementUserInfoKey, NSView,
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
    static WEBVIEWS: RefCell<HashMap<String, Weak<BrowserView>>> = RefCell::default();
}

/// Returns the live browser for this ID on the calling thread.
pub fn lookup(id: &str) -> Option<Retained<WKWebView>> {
    WEBVIEWS.with_borrow_mut(|views| {
        let view = views.get(id)?.load();
        if view.is_none() {
            views.remove(id);
        }
        view.map(|v| v.ivars().webview.clone())
    })
}

pub fn refresh_theme() {
    let views =
        WEBVIEWS.with_borrow(|views| views.values().filter_map(Weak::load).collect::<Vec<_>>());
    for view in views {
        view.apply_theme();
    }
}

pub fn page_title(id: &str) -> Option<String> {
    let view = lookup(id)?;
    let title = unsafe { view.title() }?.to_string();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then(|| title.chars().take(160).collect())
}

fn color(key: &str) -> Retained<NSColor> {
    let c = gpui::Rgba::from(crate::settings::color(key));
    NSColor::colorWithSRGBRed_green_blue_alpha(c.r.into(), c.g.into(), c.b.into(), c.a.into())
}

mod automation;
mod navigation;
mod pointer;
mod start;
mod tools;
pub use pointer::mouse;
mod screenshot;
pub use automation::command;

const OBSERVED_KEYS: [&str; 4] = ["title", "URL", "canGoBack", "canGoForward"];

struct BrowserControls {
    webview: Retained<WKWebView>,
    navigation: Retained<navigation::NavDelegate>,
    tools: tools::Tools,
    back: Retained<NSButton>,
    forward: Retained<NSButton>,
    reload: Retained<NSButton>,
    address: Retained<NSTextField>,
    observing: Cell<bool>,
    mouse_down: Cell<bool>,
    title_changed: async_channel::Sender<()>,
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

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key(&self, event: &objc2_app_kit::NSEvent) -> objc2::runtime::Bool {
            if self.shortcut(event).as_bool() { return objc2::runtime::Bool::YES; }
            unsafe { msg_send![super(self), performKeyEquivalent:event] }
        }

        #[unsafe(method(browserAction:))]
        fn browser_action(&self, sender: &NSButton) {
            let idx = self.ivars().tools.buttons.iter().position(|b| ptr::eq(&**b,sender));
            self.act(idx.unwrap_or(9));
        }

        #[unsafe(method(findNext:))]
        fn find_next(&self, _sender: &NSTextField) {
            self.find(false);
        }

        #[unsafe(method(drawRect:))]
        fn draw_toolbar(&self, _dirty: NSRect) {
            let controls = self.ivars();
            color("chrome").setFill();
            NSBezierPath::fillRect(self.bounds());
            let mut field = controls.address.frame();
            field.origin.x -= 7.;
            field.origin.y -= 3.;
            field.size.width += 14.;
            field.size.height += 6.;
            color("input").setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(field, 6., 6.).fill();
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
            if _key.is_some_and(|key| key.to_string() == "title") {
                let _ = self.ivars().title_changed.try_send(());
            } else {
                self.sync_navigation();
            }
        }
    }

    unsafe impl NSObjectProtocol for BrowserView {}

    unsafe impl NSControlTextEditingDelegate for BrowserView {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_changed(&self, _notification: &NSNotification) {
            if self.ivars().tools.query.currentEditor().is_some() { self.find(false); }
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn control_text_did_end_editing(&self, notification: &NSNotification) {
            let movement = notification.userInfo().and_then(|info| {
                info.objectForKey(unsafe { NSTextMovementUserInfoKey }.as_ref())?
                    .downcast::<NSNumber>()
                    .ok()
            });
            if notification.object().as_ref().is_some_and(|o| o.downcast_ref::<NSTextField>().is_some_and(|field| ptr::eq(field, &*self.ivars().tools.query))) {
                if movement.is_some_and(|v| v.integerValue() == NSTextMovement::Cancel.0) { self.show_find(false); }
                return;
            }
            if movement.is_some_and(|value| value.integerValue() == NSTextMovement::Return.0) {
                let text = self.ivars().address.stringValue().to_string();
                if let Some(url) = address_url(&text) {
                    load(self.ivars(), &url);
                }
            }
            self.sync_address();
        }
    }

    unsafe impl NSTextFieldDelegate for BrowserView {}
);

fn safari_suffix() -> Option<Retained<NSString>> {
    use objc2_foundation::NSBundle;
    let safari = NSBundle::bundleWithPath(&NSString::from_str("/Applications/Safari.app"))?;
    let version = safari
        .objectForInfoDictionaryKey(&NSString::from_str("CFBundleShortVersionString"))?
        .downcast::<NSString>()
        .ok()?
        .to_string();
    let mut parts = version.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    Some(NSString::from_str(&format!(
        "Version/{major}.{minor} Safari/605.1.15"
    )))
}

impl BrowserView {
    fn apply_theme(&self) {
        let c = self.ivars();
        c.address.setTextColor(Some(&color("foreground")));
        c.tools.status.setTextColor(Some(&color("ansi1")));
        c.tools.query.setTextColor(Some(&color("foreground")));
        c.tools.query.setBackgroundColor(Some(&color("input")));
        for button in [&c.back, &c.forward, &c.reload]
            .into_iter()
            .chain(c.tools.buttons.iter())
        {
            button.setContentTintColor(Some(&color("muted")));
        }
        self.setNeedsDisplay(true);
    }

    fn new(
        mtm: MainThreadMarker,
        title_changed: async_channel::Sender<()>,
        new_window: async_channel::Sender<String>,
        selection: async_channel::Sender<String>,
    ) -> Retained<Self> {
        // a background tab needs a viewport before [GPUI] first places its native view
        let frame = NSRect::new(NSPoint::default(), NSSize::new(1024., 804.));
        let config = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            if let Some(suffix) = safari_suffix() {
                config.setApplicationNameForUserAgent(Some(&suffix));
            }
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
            button.setBordered(false);
            button.setToolTip(Some(&NSString::from_str(tooltip)));
            button
        };
        let address = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
        address.setBezeled(false);
        address.setBordered(false);
        address.setDrawsBackground(false);
        address.setPlaceholderString(Some(&NSString::from_str("Address")));
        let ivars = BrowserControls {
            back: button("←", "Back", sel!(goBack:)),
            forward: button("→", "Forward", sel!(goForward:)),
            reload: button("↻", "Reload", sel!(reload:)),
            tools: tools::Tools::new(mtm, selection),
            navigation: navigation::NavDelegate::install(
                &webview,
                new_window,
                title_changed.clone(),
            ),
            webview,
            address,
            observing: Cell::new(false),
            mouse_down: Cell::new(false),
            title_changed,
        };
        let view: Retained<Self> =
            unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: frame] };
        let controls = view.ivars();
        view.addSubview(&controls.webview);
        view.addSubview(&controls.back);
        view.addSubview(&controls.forward);
        view.attach_tools();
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
        view.layout_controls();
        view.apply_theme();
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
        let (page_height, field_end) = self.layout_tools(width, height);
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
        let address_x = 3.0 * button_width + 8.0;
        let text_height = 18.0_f64.min(toolbar_height);
        controls.address.setFrame(rect(
            address_x,
            page_height + (toolbar_height - text_height) / 2.,
            (field_end - address_x - 10.0).max(0.0),
            text_height,
        ));
        self.setNeedsDisplay(true);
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
        let url = current_url(&controls.webview).unwrap_or_default();
        controls
            .address
            .setStringValue(&NSString::from_str(if url == "about:blank" {
                ""
            } else {
                &url
            }));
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
        "about" if text == "about:blank" => Some(url),
        _ => None,
    }
}

fn current_url(view: &WKWebView) -> Option<String> {
    unsafe { view.URL() }?
        .absoluteString()
        .map(|u| u.to_string())
}

pub fn location(id: &str) -> Option<String> {
    let v = browser(id)?;
    let c = v.ivars();
    c.navigation
        .failed_url()
        .or_else(|| current_url(&c.webview))
}

pub fn key_action(id: &str, name: &str) -> bool {
    let Some(v) = browser(id) else { return false };
    let c = v.ivars();
    match name {
        "app.zoom_in" => v.act(5),
        "app.zoom_out" => v.act(3),
        "app.zoom_reset" => v.act(4),
        "agent.prev" => {
            let _ = unsafe { c.webview.goBack() };
        }
        "agent.next" => {
            let _ = unsafe { c.webview.goForward() };
        }
        _ => return false,
    }
    true
}

pub fn normalize(text: &str) -> Option<String> {
    address_url(text)?.absoluteString().map(|s| s.to_string())
}

fn browser(id: &str) -> Option<Retained<BrowserView>> {
    WEBVIEWS.with_borrow(|views| views.get(id)?.load())
}

pub fn refresh(id: &str) {
    if let Some(view) = browser(id) {
        view.sync_navigation();
        view.layout_controls();
    }
}

fn load(controls: &BrowserControls, url: &NSURL) -> u64 {
    let request = NSURLRequest::requestWithURL(url);
    controls.navigation.track(
        unsafe { controls.webview.loadRequest(&request) },
        &url.absoluteString().unwrap().to_string(),
    )
}

pub fn new(
    window: &mut Window,
    cx: &mut App,
    url: &str,
    id: &str,
    title_changed: async_channel::Sender<()>,
    new_window: async_channel::Sender<String>,
    selection: async_channel::Sender<String>,
    folder: Option<std::path::PathBuf>,
) -> Option<NativeView> {
    if cx.is_test() {
        return None;
    }
    let mtm = MainThreadMarker::new()?;
    let browser = BrowserView::new(mtm, title_changed, new_window, selection);
    // the browser is a live, unattached [NSView] created on the main thread
    let view = unsafe { NativeView::new(NonNull::from(&*browser).cast(), window, cx) }.ok()?;
    view.reserve_action::<herdr_shell::action::ShellAction>();
    view.reserve_action::<crate::keys::CommandBinding>();
    view.reserve_action::<crate::macos::Quit>();
    view.reserve_action::<crate::macos::Hide>();
    view.reserve_action::<crate::macos::HideOthers>();
    view.reserve_action::<crate::macos::ShowAll>();
    view.reserve_action::<crate::macos::Settings>();

    WEBVIEWS.with_borrow_mut(|views| {
        views.retain(|_, view| view.load().is_some());
        views.insert(id.to_owned(), Weak::new(&browser));
    });
    if url.is_empty() {
        let dark = gpui::Rgba::from(crate::settings::color("background")).g < 0.5;
        let page = cx
            .background_executor()
            .spawn(async move { start::page(folder, dark) });
        let weak = Weak::new(&*browser);
        cx.spawn(async move |_| {
            let html = page.await;
            if let Some(browser) = weak.load() {
                let c = browser.ivars();
                if c.navigation.idle() && current_url(&c.webview).is_none() {
                    let nav = unsafe {
                        c.webview
                            .loadHTMLString_baseURL(&NSString::from_str(&html), None)
                    };
                    c.navigation.track(nav, "about:blank");
                }
            }
        })
        .detach();
    } else if let Some(url) = address_url(url) {
        load(browser.ivars(), &url);
    }
    Some(view)
}

pub fn confirm_copy(selection: &str) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("Selected element"));
    alert.setInformativeText(&NSString::from_str(selection));
    let _ = alert.addButtonWithTitle(&NSString::from_str("Copy"));
    let _ = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    alert.runModal() == 1000
}
