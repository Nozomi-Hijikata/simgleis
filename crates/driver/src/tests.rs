use super::element_center;
use serde_json::{Value, json};

fn snapshot() -> Value {
    json!({"screen":{"width":200,"height":400},"elements":[
    {"id":"buy","enabled":true,"frame":{"x":40,"y":100,"width":20,"height":200}}
    ]})
}

#[test]
fn normalize_element_center_by_screen_dimensions() {
    assert_eq!(element_center(&snapshot(), "buy").unwrap(), [0.25, 0.5]);
}

#[test]
fn require_exact_identifier() {
    assert!(element_center(&snapshot(), "bu").is_err());
}

#[test]
fn reject_ambiguous_identifier() {
    let mut s = snapshot();
    let other = s["elements"][0].clone();
    s["elements"].as_array_mut().unwrap().push(other);
    assert!(element_center(&s, "buy").is_err());
}

#[test]
fn require_enabled_element() {
    for enabled in [json!(false), Value::Null] {
        let mut s = snapshot();
        s["elements"][0]["enabled"] = enabled;
        assert!(element_center(&s, "buy").is_err());
    }
}

#[test]
fn reject_missing_or_invalid_dimensions() {
    for key in [
        "/screen/width",
        "/screen/height",
        "/elements/0/frame/width",
        "/elements/0/frame/height",
    ] {
        for value in [Value::Null, json!(0), json!(-1)] {
            let mut s = snapshot();
            *s.pointer_mut(key).unwrap() = value;
            assert!(element_center(&s, "buy").is_err(), "{key}");
        }
    }
}

#[test]
fn reject_offscreen_center() {
    let mut s = snapshot();
    s["elements"][0]["frame"]["x"] = json!(200);
    assert!(element_center(&s, "buy").is_err());
}
