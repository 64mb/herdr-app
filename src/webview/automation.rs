use super::{address_url, load, lookup};
use objc2::MainThreadOnly;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSError, NSString};
use serde_json::{Value, json};
use std::sync::mpsc::Sender;

fn expression(name: &str, args: &Value) -> Result<String, &'static str> {
    match name {
        "web.move" | "web.drag" | "web.scroll" => super::pointer::expression(name,args),
        "web.snapshot" => Ok(r#"({text: (document.body?.innerText || '').slice(0, 100000),
            elements: Array.from(document.querySelectorAll('a,button,input,textarea,select,[role],[contenteditable]'))
                .filter(e => e.getClientRects().length).slice(0, 500).map(e => ({
                    tag:e.localName, id:e.id, name:e.getAttribute('name'), role:e.getAttribute('role'),
                    label:(e.getAttribute('aria-label') || e.innerText || e.placeholder || '').slice(0,256)
                }))})"#.into()),
        "web.eval" => Ok(args["script"].as_str().ok_or("expected script string")?.into()),
        "web.click" | "web.fill" => {
            let selector = json!(args["selector"].as_str().ok_or("expected CSS selector")?);
            let action = if name == "web.click" {
                "if(e.matches(':disabled,[aria-disabled=true]')) throw Error('disabled element'); e.click()".to_owned()
            } else {
                let value = json!(args["value"].as_str().ok_or("expected value string")?);
                format!(r#"if (!e.matches('input,textarea') || e.disabled || e.readOnly) throw Error('not editable');
                    e.focus(); Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value').set.call(e,{value});
                    for (const type of ['input','change']) e.dispatchEvent(new Event(type,{{bubbles:true}}))"#)
            };
            Ok(format!("(() => {{const e=document.querySelector({selector}); if(!e) throw Error('element not found'); {action}; return true}})()"))
        }
        _ => Err("unknown browser command"),
    }
}

pub fn command(id: &str, name: &str, args: &Value, reply: &mut Option<Sender<Value>>) -> Value {
    let Some(view) = lookup(id) else {
        return json!({"error":"browser is closed"});
    };
    // [lookup] only returns live views on the main thread
    unsafe {
        match name {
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
                return json!({"pane":id,
                "url":view.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string()),
                "title":view.title().map(|s|s.to_string()),"loading":view.isLoading(),
                "back":view.canGoBack(),"forward":view.canGoForward()});
            }
            "web.navigate" => {
                let Some(url) = args["url"].as_str().and_then(address_url) else {
                    return json!({"error":"invalid web address"});
                };
                load(&view, &url);
            }
            "web.back" if view.canGoBack() => {
                let _ = view.goBack();
            }
            "web.forward" if view.canGoForward() => {
                let _ = view.goForward();
            }
            "web.back" | "web.forward" => return json!({"error":"no history entry"}),
            "web.reload" => {
                let _ = view.reload();
            }
            _ => {
                let expr = match expression(name, args) {
                    Ok(s) => s,
                    Err(e) => return json!({"error":e}),
                };
                let Some(tx) = reply.take() else {
                    return json!({"error":"requires CLI reply"});
                };
                let script = NSString::from_str(&format!(
                    "return JSON.stringify({{result:await ({expr}\n) ?? null}})"
                ));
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
