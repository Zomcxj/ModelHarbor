use crate::util::{bool_at, nested_list_str, nested_num, nested_str, num_at, set_str, str_at};
use serde_json::{Map, Value};

/// Write a value at a nested path (creating objects layer by layer when absent).
pub(super) fn set_nested_value(target: &mut Map<String, Value>, path: &[&str], value: Value) {
    let Some((&last, rest)) = path.split_last() else {
        return;
    };
    let mut cursor = target;
    for key in rest {
        if !cursor.get(*key).is_some_and(|v| v.is_object()) {
            cursor.insert((*key).to_string(), Value::Object(Map::new()));
        }
        cursor = cursor
            .get_mut(*key)
            .and_then(Value::as_object_mut)
            .expect("刚刚创建");
    }
    cursor.insert(last.to_string(), value);
}

/// Delete a nested path's final key. An emptied parent object is kept (harmless; avoids re-descent logic).
pub(super) fn remove_nested_key(target: &mut Map<String, Value>, path: &[&str]) {
    let Some((&last, rest)) = path.split_last() else {
        return;
    };
    // Descend layer by layer; any non-object layer means nothing to do.
    let mut cursor = target;
    for key in rest {
        let Some(next) = cursor.get_mut(*key).and_then(Value::as_object_mut) else {
            return;
        };
        cursor = next;
    }
    cursor.remove(last);
}

pub(super) fn changed_str(raw: &Value, key: &str, current: &str) -> bool {
    current != str_at(raw, key)
}

pub(super) fn changed_num(raw: &Value, key: &str, current: &str) -> bool {
    raw.get(key)
        .and_then(Value::as_str)
        .map(|value| value != current)
        .unwrap_or_else(|| current != num_at(raw, key))
}

pub(super) fn changed_nested_num(raw: &Value, path: &[&str], current: &str) -> bool {
    let mut value = raw;
    for key in path {
        let Some(next) = value.get(*key) else {
            return !current.is_empty();
        };
        value = next;
    }
    value
        .as_str()
        .map(|original| original != current)
        .unwrap_or_else(|| current != nested_num(raw, path))
}

pub(super) fn changed_nested_str(raw: &Value, path: &[&str], current: &str) -> bool {
    current != nested_str(raw, path)
}

pub(super) fn changed_list(raw: &Value, path: &[&str], current: &str) -> bool {
    current != nested_list_str(raw, path)
}

pub(super) fn changed_bool(raw: &Value, key: &str, current: bool) -> bool {
    raw.get(key).is_some() && current != bool_at(raw, key) || raw.get(key).is_none() && current
}

/// Nested-path variant of [`changed_bool`]: broken paths or non-bool values count as false.
pub(super) fn changed_nested_bool(raw: &Value, path: &[&str], current: bool) -> bool {
    let mut value = raw;
    for key in path {
        let Some(next) = value.get(*key) else {
            return current;
        };
        value = next;
    }
    current != value.as_bool().unwrap_or(false)
}

pub(super) fn set_changed_str(m: &mut Map<String, Value>, raw: &Value, key: &str, current: &str) {
    if changed_str(raw, key, current) {
        set_str(m, key, current);
    }
}

/// Write capabilities.<key> (keeping other existing keys inside capabilities).
pub(super) fn set_capability(m: &mut Map<String, Value>, key: &str, value: Value) {
    let mut cap = m
        .get("capabilities")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    cap.insert(key.into(), value);
    m.insert("capabilities".into(), Value::Object(cap));
}

/// Comma-separated modality list write: written only when changed; an empty string removes the key.
pub(super) fn set_list(target: &mut Map<String, Value>, key: &str, changed: bool, text: &str) {
    if !changed {
        return;
    }
    let values: Vec<Value> = text
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|value| Value::String(value.to_string()))
        .collect();
    if values.is_empty() {
        target.remove(key);
    } else {
        target.insert(key.into(), Value::Array(values));
    }
}

/// Whether raw is an empty object (treated as a new entry).
pub(super) fn raw_object_is_empty(raw: &Value) -> bool {
    match raw.as_object() {
        Some(obj) => obj.is_empty(),
        None => true,
    }
}
