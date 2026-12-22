use async_channel::Sender;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAlert, NSOpenPanel, NSSavePanel, NSTextField};
use objc2_foundation::{
    NSArray, NSError, NSHTTPURLResponse, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSURL, NSURLResponse,
};
use objc2_web_kit::{
    WKDownload, WKDownloadDelegate, WKFrameInfo, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKOpenPanelParameters, WKUIDelegate, WKWebView,
    WKWebViewConfiguration, WKWindowFeatures,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ptr;

struct State {
    nav: Option<Retained<WKNavigation>>,
    id: u64,
    provisional: bool,
    state: &'static str,
    url: String,
    error: Option<String>,
    code: Option<isize>,
    download: Value,
}

impl State {
    fn matches(&self, nav: Option<&WKNavigation>) -> bool {
        self.nav.as_deref().map(ptr::from_ref) == nav.map(ptr::from_ref)
    }
}

pub(super) struct NavDelegateIvars {
    state: RefCell<State>,
    new_window: Sender<String>,
    changed: Sender<()>,
}

fn current_url(view: &WKWebView) -> Option<String> {
    unsafe { view.URL() }?
        .absoluteString()
        .map(|s| s.to_string())
}

fn dialog(frame: &WKFrameInfo, message: &NSString, cancel: bool) -> Retained<NSAlert> {
    let alert = NSAlert::new(frame.mtm());
    let host = unsafe { frame.request() }
        .URL()
        .and_then(|u| u.host())
        .map(|s| s.to_string())
        .unwrap_or_default();
    alert.setMessageText(&NSString::from_str(&format!("Web page {host}")));
    alert.setInformativeText(message);
    let _ = alert.addButtonWithTitle(&NSString::from_str("OK"));
    if cancel {
        let _ = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    }
    alert
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = NavDelegateIvars]
    #[name = "HerdrWebNavDelegate"]
    pub(super) struct NavDelegate;

    unsafe impl NSObjectProtocol for NavDelegate {}

    unsafe impl WKNavigationDelegate for NavDelegate {
        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, view: &WKWebView, nav: Option<&WKNavigation>) {
            if !self.ivars().state.borrow().matches(nav) || nav.is_none() {
                self.track(
                    nav.map(objc2::Message::retain),
                    &current_url(view).unwrap_or_default(),
                );
            }
            self.ivars().state.borrow_mut().provisional = true;
        }
        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, view: &WKWebView, nav: Option<&WKNavigation>) {
            self.complete(view, nav, None);
        }
        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn provisional_failed(
            &self,
            view: &WKWebView,
            nav: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.complete(view, nav, Some(error));
        }
        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed(&self, view: &WKWebView, nav: Option<&WKNavigation>, error: &NSError) {
            self.complete(view, nav, Some(error));
        }
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(
            &self,
            _view: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            handler.call((if unsafe { action.shouldPerformDownload() } {
                WKNavigationActionPolicy::Download
            } else {
                WKNavigationActionPolicy::Allow
            },));
        }
        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _view: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let attachment = unsafe { response.response() }
                .downcast_ref::<NSHTTPURLResponse>()
                .and_then(|r| r.valueForHTTPHeaderField(&NSString::from_str("Content-Disposition")))
                .is_some_and(|s| {
                    s.to_string()
                        .split(';')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .eq_ignore_ascii_case("attachment")
                });
            handler.call((if attachment || !unsafe { response.canShowMIMEType() } {
                WKNavigationResponsePolicy::Download
            } else {
                WKNavigationResponsePolicy::Allow
            },));
        }
        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(
            &self,
            _web_view: &WKWebView,
            _response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }
        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(
            &self,
            _web_view: &WKWebView,
            _action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }
    }
    unsafe impl WKUIDelegate for NavDelegate {
        #[unsafe(method(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            _web_view: &WKWebView,
            _config: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> *mut WKWebView {
            if let Some(url) = unsafe { action.request().URL().and_then(|u| u.absoluteString()) } {
                let url = url.to_string();
                if url.starts_with("https://") || url.starts_with("http://") || url == "about:blank"
                {
                    let _ = self.ivars().new_window.try_send(url);
                }
            }
            std::ptr::null_mut()
        }
        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn js_alert(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            _frame: &WKFrameInfo,
            handler: &block2::DynBlock<dyn Fn()>,
        ) {
            dialog(_frame, message, false).runModal();
            handler.call(());
        }
        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn js_confirm(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            _frame: &WKFrameInfo,
            handler: &block2::DynBlock<dyn Fn(Bool)>,
        ) {
            handler.call((Bool::new(dialog(_frame, message, true).runModal() == 1000),));
        }
        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn js_prompt(
            &self,
            _web_view: &WKWebView,
            prompt: &NSString,
            default_text: Option<&NSString>,
            _frame: &WKFrameInfo,
            handler: &block2::DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let alert = dialog(_frame, prompt, true);
            let field = NSTextField::initWithFrame(
                NSTextField::alloc(self.mtm()),
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(300., 24.)),
            );
            if let Some(s) = default_text {
                field.setStringValue(s);
            }
            alert.setAccessoryView(Some(&field));
            let result = (alert.runModal() == 1000).then(|| field.stringValue());
            handler.call((result
                .as_deref()
                .map_or(ptr::null_mut(), |s| ptr::from_ref(s).cast_mut()),));
        }
        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_panel(
            &self,
            _web_view: &WKWebView,
            params: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            handler: &block2::DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let multiple = unsafe { params.allowsMultipleSelection() };
            let panel = NSOpenPanel::openPanel(self.mtm());
            panel.setAllowsMultipleSelection(multiple);
            let urls = (panel.runModal() == 1).then(|| panel.URLs());
            let ptr = urls.as_ref().map_or(std::ptr::null_mut(), |a| {
                Retained::as_ptr(a) as *mut NSArray<NSURL>
            });
            handler.call((ptr,));
        }
    }

    unsafe impl WKDownloadDelegate for NavDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            _download: &WKDownload,
            _response: &NSURLResponse,
            suggested: &NSString,
            handler: &block2::DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let url = if unsafe { _download.isUserInitiated() } {
                let panel = NSSavePanel::savePanel(self.mtm());
                panel.setNameFieldStringValue(suggested);
                if panel.runModal() == 1 {
                    panel.URL()
                } else {
                    None
                }
            } else {
                None
            };
            self.download(
                if url.is_some() {
                    "downloading"
                } else {
                    "cancelled"
                },
                None,
            );
            handler.call((url
                .as_deref()
                .map_or(ptr::null_mut(), |u| ptr::from_ref(u).cast_mut()),));
        }
        #[unsafe(method(downloadDidFinish:))]
        fn download_finished(&self, _download: &WKDownload) {
            self.download("finished", None);
        }
        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(
            &self,
            _download: &WKDownload,
            error: &NSError,
            _resume: *mut objc2_foundation::NSData,
        ) {
            self.download("failed", Some(error.localizedDescription().to_string()));
        }
    }
);
fn failing_url(error: &NSError) -> Option<String> {
    let info = error.userInfo();
    let key = NSString::from_str("NSErrorFailingURLStringKey");
    let obj = info.objectForKey(&key)?;
    let s = obj.downcast_ref::<NSString>()?;
    Some(s.to_string())
}

impl NavDelegate {
    pub(super) fn install(
        view: &WKWebView,
        new_window: Sender<String>,
        changed: Sender<()>,
    ) -> Retained<Self> {
        let this = Self::alloc(view.mtm()).set_ivars(NavDelegateIvars {
            state: RefCell::new(State {
                nav: None,
                id: 0,
                provisional: false,
                state: "idle",
                url: String::new(),
                error: None,
                code: None,
                download: Value::Null,
            }),
            new_window,
            changed,
        });
        unsafe {
            let delegate: Retained<Self> = msg_send![super(this), init];
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            delegate
        }
    }

    pub(super) fn track(&self, nav: Option<Retained<WKNavigation>>, url: &str) -> u64 {
        let mut s = self.ivars().state.borrow_mut();
        s.id += 1;
        s.nav = nav;
        s.url = url.to_owned();
        s.provisional = false;
        s.state = if s.nav.is_some() { "loading" } else { "failed" };
        s.error = s
            .nav
            .is_none()
            .then(|| "WebKit did not start the navigation".to_owned());
        s.code = None;
        let _ = self.ivars().changed.try_send(());
        s.id
    }

    fn complete(&self, view: &WKWebView, nav: Option<&WKNavigation>, error: Option<&NSError>) {
        let mut s = self.ivars().state.borrow_mut();
        if !s.matches(nav) {
            return;
        }
        if let Some(error) = error {
            if matches!(error.code(), -999 | 102) {
                s.state = "cancelled";
            } else {
                s.state = "failed";
                s.code = Some(error.code());
                s.error = Some(error.localizedDescription().to_string());
                if let Some(url) = failing_url(error) {
                    s.url = url;
                }
            }
        } else {
            s.state = "finished";
            if let Some(url) = current_url(view) {
                s.url = url;
            }
        }
        let _ = self.ivars().changed.try_send(());
    }

    fn download(&self, state: &str, error: Option<String>) {
        self.ivars().state.borrow_mut().download = json!({"state":state,"error":error});
        let _ = self.ivars().changed.try_send(());
    }

    pub(super) fn idle(&self) -> bool {
        self.ivars().state.borrow().id == 0
    }

    pub(super) fn status(&self, view: &WKWebView) -> Value {
        let url = current_url(view);
        let loading = unsafe { view.isLoading() };
        let mut s = self.ivars().state.borrow_mut();
        // same-document history and fragment changes can finish without a provisional load
        if s.state == "loading" && !s.provisional && !loading && url.as_ref() == Some(&s.url) {
            s.state = "finished";
        }
        let url = if s.state == "finished" {
            url.as_ref().unwrap_or(&s.url)
        } else {
            &s.url
        };
        json!({"id":s.id,"state":s.state,"url":url,"error":s.error,"code":s.code,"download":s.download})
    }

    pub(super) fn failed_url(&self) -> Option<String> {
        let s = self.ivars().state.borrow();
        (s.state == "failed" && !s.url.is_empty()).then(|| s.url.clone())
    }

    pub(super) fn error(&self) -> Option<String> {
        self.ivars().state.borrow().error.clone()
    }
}
