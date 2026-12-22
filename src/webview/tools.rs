use super::*;
use objc2::runtime::Bool;
use objc2_app_kit::{NSEvent, NSEventModifierFlags};
use objc2_foundation::NSError;
use objc2_web_kit::{WKContentWorld, WKFindConfiguration, WKFindResult};

pub(super) struct Tools {
    pub(super) buttons: Vec<Retained<NSButton>>,
    pub(super) query: Retained<NSTextField>,
    pub(super) status: Retained<NSTextField>,
    pub(super) searching: Cell<bool>,
    pub(super) viewport: Cell<usize>,
    pub(super) selection: async_channel::Sender<String>,
    picking: Cell<bool>,
}

const PRESETS: [(&str, f64, f64); 3] =
    [("Auto", 0., 0.), ("390", 390., 844.), ("768", 768., 1024.)];

impl Tools {
    pub(super) fn new(mtm: MainThreadMarker, selection: async_channel::Sender<String>) -> Self {
        let buttons = [
            ("Find", "Find on page (⌘F)"),
            ("Auto", "Viewport · Auto / 390 / 768 px"),
            ("Pick", "Select an element · Escape to cancel"),
            ("−", "Zoom out (⌘−)"),
            ("100%", "Reset page zoom (⌘0)"),
            ("+", "Zoom in (⌘+)"),
            ("↑", "Previous match"),
            ("↓", "Next match"),
            ("×", "Close find"),
        ]
        .into_iter()
        .map(|(title, tip)| {
            let b = unsafe {
                NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, mtm)
            };
            b.setBordered(false);
            b.setToolTip(Some(&NSString::from_str(tip)));
            b
        })
        .collect();
        let query = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
        query.setPlaceholderString(Some(&NSString::from_str("Find on page")));
        let status = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        Self {
            buttons,
            query,
            status,
            selection,
            picking: Cell::new(false),
            searching: Cell::new(false),
            viewport: Cell::new(0),
        }
    }
}

impl BrowserView {
    pub(super) fn attach_tools(&self) {
        let c = self.ivars();
        for button in c.tools.buttons.iter().chain([&c.reload]) {
            self.addSubview(button);
            unsafe {
                let _: () = msg_send![&**button, setTarget:self];
                let _: () = msg_send![&**button, setAction:sel!(browserAction:)];
            }
        }
        self.addSubview(&c.tools.query);
        self.addSubview(&c.tools.status);
        unsafe {
            let _: () = msg_send![&*c.tools.query, setTarget:self];
            let _: () = msg_send![&*c.tools.query, setAction:sel!(findNext:)];
            c.tools
                .query
                .setDelegate(Some(ProtocolObject::from_ref(self)));
        }
    }

    pub(super) fn find(&self, backwards: bool) {
        let c = self.ivars();
        let field = &c.tools.query;
        let query = field.stringValue();
        let weak = Weak::new(self);
        let text = query.clone();
        let done = block2::RcBlock::new(move |result: NonNull<WKFindResult>| {
            if let Some(view) = weak.load() {
                let f = &view.ivars().tools.query;
                if f.stringValue() == text {
                    let found = unsafe { result.as_ref().matchFound() };
                    f.setTextColor(Some(&color(if found || text.is_empty() {
                        "foreground"
                    } else {
                        "ansi1"
                    })));
                }
            }
        });
        unsafe {
            let config = WKFindConfiguration::new(self.mtm());
            config.setBackwards(backwards);
            config.setWraps(true);
            c.webview
                .findString_withConfiguration_completionHandler(&query, Some(&config), &done);
        }
    }

    pub(super) fn show_find(&self, show: bool) {
        let c = self.ivars();
        c.tools.searching.set(show);
        self.layout_controls();
        if show {
            unsafe {
                c.tools.query.selectText(None);
            }
        } else {
            c.tools.query.setStringValue(&NSString::from_str(""));
            self.find(false);
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(&c.webview));
            }
        }
    }

    pub(super) fn zoom(&self, percent: usize) {
        let c = self.ivars();
        let percent = percent.clamp(50, 200);
        unsafe {
            c.webview.setPageZoom(percent as f64 / 100.);
        }
        c.tools.buttons[4].setTitle(&NSString::from_str(&format!("{percent}%")));
        self.layout_controls();
    }

    pub(super) fn set_viewport(&self, preset: usize) {
        let c = self.ivars();
        c.tools.viewport.set(preset);
        c.tools.buttons[1].setTitle(&NSString::from_str(PRESETS[preset].0));
        self.layout_controls();
    }

    pub(super) fn pick(&self) {
        let c = self.ivars();
        let weak = Weak::new(self);
        let was_active = c.tools.picking.replace(true);
        c.tools.buttons[2].setTitle(&NSString::from_str("Stop"));
        let done = block2::RcBlock::new(move |result: *mut AnyObject, _error: *mut NSError| {
            let Some(view) = weak.load() else { return };
            let tools = &view.ivars().tools;
            tools.picking.set(false);
            tools.buttons[2].setTitle(&NSString::from_str("Pick"));
            if let Some(text) =
                unsafe { result.as_ref() }.and_then(|s| s.downcast_ref::<NSString>())
            {
                let _ = tools.selection.try_send(text.to_string());
            }
        });
        let source = if was_active {
            "globalThis.herdrCancelPick?.(); return null"
        } else {
            include_str!("pick.js")
        };
        unsafe {
            c.webview
                .callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(source),
                    None,
                    None,
                    &WKContentWorld::defaultClientWorld(self.mtm()),
                    Some(&done),
                );
        }
    }

    pub(super) fn act(&self, idx: usize) {
        let c = self.ivars();
        let percent = unsafe { (c.webview.pageZoom() * 100.).round() as usize };
        match idx {
            0 => self.show_find(true),
            1 => self.set_viewport((c.tools.viewport.get() + 1) % PRESETS.len()),
            2 => self.pick(),
            3 => self.zoom(percent.saturating_sub(10)),
            4 => self.zoom(100),
            5 => self.zoom(percent + 10),
            6 | 7 => self.find(idx == 6),
            8 => self.show_find(false),
            _ => {
                self.reload();
            }
        }
    }

    pub(super) fn reload(&self) -> u64 {
        let c = self.ivars();
        if let Some(url) = c.navigation.failed_url().as_deref().and_then(address_url) {
            return load(c, &url);
        }
        let url = current_url(&c.webview).unwrap_or_default();
        c.navigation.track(unsafe { c.webview.reload() }, &url)
    }

    pub(super) fn shortcut(&self, event: &NSEvent) -> Bool {
        let flags = event.modifierFlags();
        if flags.contains(NSEventModifierFlags::Command)
            && !flags.intersects(NSEventModifierFlags::Control | NSEventModifierFlags::Option)
        {
            let key = event
                .charactersIgnoringModifiers()
                .map(|s| s.to_string().to_lowercase())
                .unwrap_or_default();
            match key.as_str() {
                "l" => unsafe { self.ivars().address.selectText(None) },
                "f" => self.show_find(true),
                "r" => {
                    self.reload();
                }
                "g" if self.ivars().tools.searching.get() => {
                    self.find(flags.contains(NSEventModifierFlags::Shift))
                }
                _ => return Bool::NO,
            }
            return Bool::YES;
        }
        Bool::NO
    }

    pub(super) fn layout_tools(&self, width: f64, height: f64) -> (f64, f64) {
        let c = self.ivars();
        let tools = &c.tools;
        let search = tools.searching.get();
        let notice = c.navigation.error().map(|error| {
            let host = c
                .navigation
                .failed_url()
                .as_deref()
                .and_then(address_url)
                .and_then(|url| url.host())
                .map(|host| format!(" · {host}"))
                .unwrap_or_default();
            format!("Load failed{host} · Reload to retry · {error}")
        });
        let secondary = 32. * (u8::from(search) + u8::from(notice.is_some())) as f64;
        let page_h = (height - 36. - secondary).max(0.);
        let (_, w, h) = PRESETS[tools.viewport.get()];
        let scale = unsafe { c.webview.pageZoom() };
        let w = if w > 0. {
            (w * scale).min(width)
        } else {
            width
        };
        let h = if h > 0. {
            (h * scale).min(page_h)
        } else {
            page_h
        };
        let rect = |x, y, w, h| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        c.webview
            .setFrame(rect((width - w) / 2., (page_h - h) / 2., w, h));
        let mut x = width - 5.;
        for (i, size) in [(5, 26.), (4, 48.), (3, 26.), (2, 42.), (1, 48.), (0, 42.)] {
            let b = &tools.buttons[i];
            let show = width >= if i >= 3 { 510. } else { 365. };
            b.setHidden(!show);
            if show {
                x -= size;
                b.setFrame(rect(x, height - 30., size, 24.));
            }
        }
        tools.status.setHidden(notice.is_none());
        if let Some(s) = notice {
            tools.status.setStringValue(&NSString::from_str(&s));
            tools.status.setFrame(rect(
                10.,
                page_h + if search { 38. } else { 6. },
                (width - 20.).max(0.),
                21.,
            ));
        }
        tools.query.setHidden(!search);
        tools
            .query
            .setFrame(rect(9., page_h + 5., (width - 111.).max(0.), 22.));
        for (j, b) in tools.buttons[6..].iter().enumerate() {
            b.setHidden(!search);
            b.setFrame(rect(width - 96. + j as f64 * 30., page_h + 3., 30., 26.));
        }
        ((height - 36.).max(0.), x)
    }
}
