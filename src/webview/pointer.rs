use serde_json::{Value, json};

pub(super) fn expression(name: &str, args: &Value) -> Result<String, &'static str> {
    let number = |key: &str| args[key].as_f64().filter(|v| v.is_finite());
    let point = match (number("x"), number("y")) {
        (Some(x), Some(y)) if x >= 0. && y >= 0. => json!([x, y]),
        _ if name == "web.scroll" && args.get("x").is_none() && args.get("y").is_none() => {
            Value::Null
        }
        _ => return Err("expected nonnegative viewport coordinates x and y"),
    };
    if name == "web.drag" {
        let end = json!([
            number("to_x").ok_or("invalid to_x")?,
            number("to_y").ok_or("invalid to_y")?
        ]);
        return Ok(format!("({})({point}, {end})", include_str!("drag.js")));
    }
    let delta = if name == "web.scroll" {
        let dx = if args.get("dx").is_none() {
            0.
        } else {
            number("dx").ok_or("invalid dx")?
        };
        json!([dx, number("dy").ok_or("invalid dy")?])
    } else {
        Value::Null
    };
    Ok(format!(
        "({})({point}, {delta})",
        include_str!("pointer.js")
    ))
}

pub fn mouse(id: &str, args: &Value, host: &gpui::Window, native: &gpui::NativeView) -> Value {
    use objc2::DefinedClass;
    let Some(browser) = super::WEBVIEWS.with_borrow(|views| views.get(id)?.load()) else {
        return json!({"error":"browser is closed"});
    };
    let view = &browser.ivars().webview;
    let pressed = &browser.ivars().mouse_down;
    let action = args["action"].as_str().unwrap_or_default();
    if matches!(action, "drag" | "up") != pressed.get() {
        return json!({"error": if pressed.get() {"release this pane's mouse first"} else {"send down to this pane first"}});
    }
    use objc2::{msg_send, runtime::NSObjectProtocol, sel};
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::NSPoint;
    let (Some(x), Some(y)) = (args["x"].as_f64(), args["y"].as_f64()) else {
        return json!({"error":"expected numeric x and y"});
    };
    let Some(window) = view.window() else {
        return json!({"error":"browser is not attached"});
    };
    let visible = window.isKeyWindow() && window.isVisible() && !view.isHiddenOrHasHiddenAncestor();
    let bounds = view.bounds();
    let zoom = unsafe { view.pageZoom() * view.magnification() };
    let (x, y) = (x * zoom, y * zoom);
    let inside = (0.0..bounds.size.width).contains(&x) && (0.0..bounds.size.height).contains(&y);
    let y = if view.isFlipped() {
        y
    } else {
        bounds.size.height - y
    };
    let mut point =
        view.convertPoint_toView(NSPoint::new(bounds.origin.x + x, bounds.origin.y + y), None);
    let position = gpui::point(
        gpui::px(point.x as f32),
        host.viewport_size().height - gpui::px(point.y as f32),
    );
    let hit = visible && inside && native.receives_pointer_at(host, position);
    if !hit {
        if action != "up" {
            return json!({"error":"point is not on the visible page in the active Herdr window"});
        }
        // finish the gesture outside the document, never click through a covering dialog
        point = view.convertPoint_toView(NSPoint::new(-1., -1.), None);
    }
    let send = |kind| {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut time) };
        let timestamp = time.tv_sec as f64 + time.tv_nsec as f64 / 1e9;
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            point,
            NSEventModifierFlags::empty(),
            timestamp,
            window.windowNumber(),
            None,
            0,
            if kind == NSEventType::MouseMoved { 0 } else { 1 },
            0.,
        );
        let Some(event) = event else { return false };
        match kind {
            NSEventType::MouseMoved => {
                // use the per-view simulator because [mouseMoved:] can filter events against the physical pointer
                if !view.respondsToSelector(sel!(_simulateMouseMove:)) {
                    return false;
                }
                unsafe {
                    let _: () = msg_send![view, _simulateMouseMove: &*event];
                }
            }
            NSEventType::LeftMouseDown => view.mouseDown(&event),
            NSEventType::LeftMouseDragged => view.mouseDragged(&event),
            NSEventType::LeftMouseUp => view.mouseUp(&event),
            _ => return false,
        }
        true
    };
    let sent = match action {
        "move" => send(NSEventType::MouseMoved),
        "click" => send(NSEventType::LeftMouseDown) && send(NSEventType::LeftMouseUp),
        "down" => send(NSEventType::LeftMouseDown),
        "drag" => send(NSEventType::LeftMouseDragged),
        "up" => send(NSEventType::LeftMouseUp),
        _ => return json!({"error":"expected move, click, down, drag or up"}),
    };
    if sent {
        pressed.set(matches!(action, "down" | "drag"));
        json!({"sent":true, "releasedOutside": !hit})
    } else {
        json!({"error":"native event unavailable, use web.move for DOM movement"})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_arguments() {
        assert!(expression("web.drag", &json!({"x":0,"y":1,"to_y":5})).is_err());
        assert!(expression("web.move", &json!({"x":0,"y":1})).is_ok());
        assert!(expression("web.move", &json!({"x":-1,"y":1})).is_err());
        assert!(expression("web.scroll", &json!({"dy":-100})).is_ok());
        assert!(expression("web.scroll", &json!({"x":1,"dy":100})).is_err());
        assert!(expression("web.scroll", &json!({"dy":"bad"})).is_err());
    }
}
