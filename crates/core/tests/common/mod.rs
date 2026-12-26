use serde_json::Value;

/// Compares as JSON, naming the first difference. 45000 in a recording equals our 45000.0.
#[track_caller]
pub fn same(ours: &impl serde::Serialize, theirs: &impl serde::Serialize, what: &str) {
    let (ours, theirs) = (serde_json::to_value(ours).unwrap(), serde_json::to_value(theirs).unwrap());
    if let Some(difference) = difference(&ours, &theirs, "") {
        panic!("{what}: {difference}");
    }
}

fn difference(ours: &Value, theirs: &Value, path: &str) -> Option<String> {
    let keys = |value: &Value| value.as_object().map(|fields| fields.keys().cloned().collect::<Vec<_>>());
    match (ours, theirs) {
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => None,
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).enumerate().find_map(|(i, (a, b))| difference(a, b, &format!("{path}/{i}")))
        }
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() && a.keys().all(|key| b.contains_key(key)) => {
            a.iter().find_map(|(key, value)| difference(value, &b[key], &format!("{path}/{key}")))
        }
        (Value::Object(_), Value::Object(_)) => Some(format!("{path} has {:?}, not {:?}", keys(ours)?, keys(theirs)?)),
        _ if ours == theirs => None,
        _ => Some(format!("{path} is {ours}, not {theirs}")),
    }
}
