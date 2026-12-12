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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_arguments() {
        assert!(expression("web.move", &json!({"x":0,"y":1})).is_ok());
        assert!(expression("web.move", &json!({"x":-1,"y":1})).is_err());
        assert!(expression("web.scroll", &json!({"dy":-100})).is_ok());
        assert!(expression("web.scroll", &json!({"x":1,"dy":100})).is_err());
        assert!(expression("web.scroll", &json!({"dy":"bad"})).is_err());
    }
}
