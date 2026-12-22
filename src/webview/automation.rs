use super::{address_url, browser, load};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_foundation::{NSError, NSString};
use serde_json::{Value, json};
use std::sync::mpsc::Sender;

fn expression(name: &str, args: &Value) -> Result<String, &'static str> {
    match name {
        "web.move" | "web.drag" | "web.scroll" => super::pointer::expression(name, args),
        "web.eval" => Ok(args["script"]
            .as_str()
            .ok_or("expected script string")?
            .into()),
        "web.snapshot" | "web.click" | "web.fill" | "web.check" => {
            if name != "web.snapshot" && !args["selector"].is_string() {
                return Err("expected CSS selector");
            }
            if args.get("index").is_some_and(|index| !index.is_u64()) {
                return Err("expected zero-based index");
            }
            if name == "web.fill" && !args["value"].is_string() {
                return Err("expected value string");
            }
            if name == "web.check" && !args["value"].is_boolean() {
                return Err("expected boolean value");
            }
            Ok(format!(
                "({})({}, {}, {}, {})",
                include_str!("elements.js"),
                json!(name),
                args["selector"],
                args["index"],
                args["value"]
            ))
        }
        _ => Err("unknown browser command"),
    }
}

pub fn command(id: &str, name: &str, args: &Value, reply: &mut Option<Sender<Value>>) -> Value {
    let Some(browser) = browser(id) else {
        return json!({"error":"browser is closed"});
    };
    let controls = browser.ivars();
    let view = &controls.webview;
    unsafe {
        match name {
            "web.pick" => {
                if view.window().is_none() || view.isHiddenOrHasHiddenAncestor() {
                    return json!({"error":"show the browser pane before picking"});
                }
                browser.pick();
            }
            "web.find" => {
                let Some(text) = args["text"].as_str() else {
                    return json!({"error":"expected search text"});
                };
                controls
                    .tools
                    .query
                    .setStringValue(&NSString::from_str(text));
                if !text.is_empty() {
                    browser.show_find(true);
                    browser.find(args["backwards"].as_bool().unwrap_or(false));
                } else {
                    browser.show_find(false);
                }
            }
            "web.zoom" => {
                let Some(percent @ 50..=200) = args["percent"].as_u64() else {
                    return json!({"error":"expected percent from 50 to 200"});
                };
                browser.zoom(percent as usize);
            }
            "web.viewport" => {
                let preset = match args["width"].as_u64() {
                    Some(0) => 0,
                    Some(390) => 1,
                    Some(768) => 2,
                    _ => return json!({"error":"expected width 0, 390 or 768"}),
                };
                browser.set_viewport(preset);
            }
            "web.inspect" => {
                let Some(enabled) = args["enabled"].as_bool() else {
                    return json!({"error":"expected boolean enabled"});
                };
                use objc2::runtime::NSObjectProtocol;
                if !view.respondsToSelector(objc2::sel!(setInspectable:)) {
                    return json!({"error":"Safari Web Inspector requires macOS 13.3 or later"});
                }
                view.setInspectable(enabled);
                return json!({"inspectable":view.isInspectable()});
            }
            "web.screenshot" => {
                let Some(path) = args["path"]
                    .as_str()
                    .filter(|s| std::path::Path::new(s).is_absolute())
                else {
                    return json!({"error":"expected absolute PNG path"});
                };
                let Some(tx) = reply.take() else {
                    return json!({"error":"requires CLI reply"});
                };
                super::screenshot::capture(&view, path, tx);
            }
            "web.status" => {
                return json!({
                    "pane":id, "navigation":controls.navigation.status(view),
                    "zoom":(view.pageZoom()*100.).round(),
                    "viewport":([0,390,768][controls.tools.viewport.get()]),
                    "url":super::current_url(view), "title":view.title().map(|s|s.to_string()),
                    "loading":view.isLoading(), "back":view.canGoBack(), "forward":view.canGoForward()
                });
            }
            "web.navigate" => {
                let Some(url) = args["url"].as_str().and_then(address_url) else {
                    return json!({"error":"invalid web address"});
                };
                return json!({"ok":true, "navigationId":load(controls, &url)});
            }
            "web.back" | "web.forward" => {
                let history = view.backForwardList();
                let item = if name == "web.back" {
                    history.backItem()
                } else {
                    history.forwardItem()
                };
                let Some(item) = item else {
                    return json!({"error":"no history entry"});
                };
                let url = item
                    .URL()
                    .absoluteString()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let Some(nav) = view.goToBackForwardListItem(&item) else {
                    return json!({"error":"cannot open history entry"});
                };
                return json!({"ok":true, "navigationId":controls.navigation.track(Some(nav), &url)});
            }
            "web.reload" => return json!({"ok":true, "navigationId":browser.reload()}),
            _ => {
                let expr = match expression(name, args) {
                    Ok(s) => s,
                    Err(e) => return json!({"error":e}),
                };
                let Some(tx) = reply.take() else {
                    return json!({"error":"requires CLI reply"});
                };
                let script = if matches!(
                    name,
                    "web.snapshot" | "web.click" | "web.fill" | "web.check"
                ) {
                    NSString::from_str(&format!("return JSON.stringify(await ({expr}))"))
                } else {
                    NSString::from_str(&format!(
                        "return JSON.stringify({{result:await ({expr}\n) ?? null}})"
                    ))
                };
                let callback =
                    block2::RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
                        let response = if let Some(err) = error.as_ref() {
                            json!({"error":err.localizedDescription().to_string()})
                        } else if let Some(text) =
                            result.as_ref().and_then(|o| o.downcast_ref::<NSString>())
                        {
                            serde_json::from_str(&text.to_string())
                                .unwrap_or_else(|_| json!({"error":"invalid script result"}))
                        } else {
                            json!({"error":"script returned no JSON"})
                        };
                        let _ = tx.send(response);
                    });
                let world = objc2_web_kit::WKContentWorld::pageWorld(view.mtm());
                view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                    &script,
                    None,
                    None,
                    &world,
                    Some(&callback),
                );
            }
        }
    }
    json!({"ok":true})
}
