use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
fn rect(node: &Value) -> Result<[f64; 4]> {
    let frame = &node["frame"];
    let number = |key: &str| frame[key].as_f64().context("invalid AX frame");
    Ok([
        number("x")?,
        number("y")?,
        number("width")?,
        number("height")?,
    ])
}

// Match the public serve-sim ax output. Keep original child indices even
// when a full-screen container is absent from the flattened result.
pub fn normalize(roots: Vec<Value>) -> Result<Value> {
    normalize_ref(&roots)
}
pub fn normalize_ref(roots: &[Value]) -> Result<Value> {
    let first = roots.first().context("empty AX tree")?;
    let screen = rect(first)?;
    ensure!(screen[2] > 0. && screen[3] > 0., "invalid AX screen");
    let mut stack: Vec<_> = roots
        .iter()
        .enumerate()
        .rev()
        .map(|(i, n)| (i.to_string(), n))
        .collect();
    let mut elements = Vec::new();
    while let Some((path, node)) = stack.pop() {
        let frame = rect(node)?;
        let full = frame.iter().zip(screen).all(|(a, b)| (a - b).abs() < 0.5);
        let role = node["role_description"]
            .as_str()
            .context("invalid AX role")?;
        let wrapper = node["type"] == "Group"
            && role.trim().eq_ignore_ascii_case("group")
            && frame[3] >= 0.95 * screen[3]
            && ["AXUniqueId", "AXLabel", "AXValue"]
                .iter()
                .all(|key| node[*key].as_str().unwrap_or("").trim().is_empty());
        if !full && !wrapper {
            elements.push(json!({
                "id":node["AXUniqueId"].as_str().unwrap_or(&path),"path":path,
                "label":node["AXLabel"].as_str().unwrap_or(""),"value":node["AXValue"].as_str().unwrap_or(""),
                "role":role,"type":node["type"],"enabled":node["enabled"]!=false,"frame":node["frame"]
            }));
            if elements.len() == 500 {
                break;
            }
        }
        let children = node["children"].as_array().context("invalid AX children")?;
        stack.extend(
            children
                .iter()
                .enumerate()
                .rev()
                .map(|(i, n)| (format!("{path}.{i}"), n)),
        );
    }
    Ok(
        json!({"screen":{"width":first["frame"]["width"],"height":first["frame"]["height"]},"elements":elements}),
    )
}
