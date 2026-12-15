use super::diff::*;
use super::schema::*;
use crate::util::{nested_num, num_at, parse_number_text, set_str, str_at};
use serde_json::{Map, Value};

#[derive(Clone)]
pub struct AgentRow {
    pub key: String,
    pub mode: String,
    pub description: String,
    pub model: String,
    pub variant: String,
    pub temperature: String,
    pub color: String,
    pub system: String,
    /// The source file's opencode schema version: decides to_value's write-back shape.
    pub schema: OpencodeSchemaVersion,
    pub raw: Value,
}

impl Default for AgentRow {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentRow {
    pub fn from(key: &str, v: &Value) -> Self {
        Self::from_with_schema(key, v, OpencodeSchemaVersion::of_agent(v))
    }

    /// Construct with an entry's schema version specified (the load path: the version follows the **file**).
    ///
    /// Per-entry sniffing ([`Self::from`]) misjudges a v2 file's minimal agent (no `request`, model without
    /// `#`) as v1: temperature reads from the top-level dead key (which the v2 runtime ignores), and saving
    /// would run the "v1→v2 conversion" that silently deletes the existing `request.body.temperature`.
    pub fn from_with_schema(key: &str, v: &Value, schema: OpencodeSchemaVersion) -> Self {
        let (model, variant, temperature) = match schema {
            OpencodeSchemaVersion::V1 => (
                str_at(v, "model").to_string(),
                str_at(v, "variant").to_string(),
                num_at(v, "temperature"),
            ),
            // v2 folds tiers into the model (`base#variant`, split at the last #) and moves temperature into request.body.
            OpencodeSchemaVersion::V2 => {
                let raw_model = str_at(v, "model");
                let (model, variant) = match raw_model.rsplit_once('#') {
                    Some((base, v)) => (base.to_string(), v.to_string()),
                    None => (raw_model.to_string(), String::new()),
                };
                (
                    model,
                    variant,
                    nested_num(v, &["request", "body", "temperature"]),
                )
            }
        };
        Self {
            key: key.to_string(),
            mode: str_at(v, "mode").to_string(),
            description: str_at(v, "description").to_string(),
            model,
            variant,
            temperature,
            color: str_at(v, "color").to_string(),
            system: str_at(v, "system").to_string(),
            schema,
            raw: v.clone(),
        }
    }

    pub fn new() -> Self {
        Self {
            key: String::new(),
            mode: "subagent".into(),
            description: String::new(),
            model: String::new(),
            variant: String::new(),
            temperature: String::new(),
            color: String::new(),
            system: String::new(),
            schema: OpencodeSchemaVersion::default(),
            raw: Value::Object(Map::new()),
        }
    }

    pub fn to_value(&self) -> Value {
        self.to_value_as(self.schema)
    }

    /// Write out per the target schema version. Same version = incremental write (only changed fields; raw
    /// key order and untouched content preserved); cross-version = conversion: drop source-specific keys and
    /// write fully in the target shape.
    pub fn to_value_as(&self, schema: OpencodeSchemaVersion) -> Value {
        let cross = self.schema != schema;
        let mut m = self.raw.as_object().cloned().unwrap_or_default();
        // Write only when the UI value differs from the original; unmodified fields keep their original key, type, and content.
        if cross {
            set_str(&mut m, "mode", &self.mode);
            set_str(&mut m, "description", &self.description);
            set_str(&mut m, "color", &self.color);
            set_str(&mut m, "system", &self.system);
        } else {
            set_changed_str(&mut m, &self.raw, "mode", &self.mode);
            set_changed_str(&mut m, &self.raw, "description", &self.description);
            set_changed_str(&mut m, &self.raw, "color", &self.color);
            set_changed_str(&mut m, &self.raw, "system", &self.system);
        }
        match schema {
            OpencodeSchemaVersion::V1 => {
                if cross {
                    // v2 → v1: tear down request.body, flatten variant / temperature.
                    m.remove("request");
                    set_str(&mut m, "model", &self.model);
                    set_str(&mut m, "variant", &self.variant);
                } else {
                    set_changed_str(&mut m, &self.raw, "model", &self.model);
                    set_changed_str(&mut m, &self.raw, "variant", &self.variant);
                }
                if cross || changed_num(&self.raw, "temperature", &self.temperature) {
                    match parse_number_text(&self.temperature) {
                        Some(v) => {
                            m.insert("temperature".into(), v);
                        }
                        None => {
                            m.remove("temperature");
                        }
                    }
                }
            }
            OpencodeSchemaVersion::V2 => {
                // v2: tiers fold into the model (`base#variant`), no standalone variant key;
                // temperature lives in request.body.temperature.
                let merged = if self.variant.is_empty() {
                    self.model.clone()
                } else {
                    format!("{}#{}", self.model, self.variant)
                };
                if cross {
                    m.remove("variant");
                    m.remove("temperature");
                    set_str(&mut m, "model", &merged);
                    match parse_number_text(&self.temperature) {
                        Some(v) => set_nested_value(&mut m, &["request", "body", "temperature"], v),
                        None => remove_nested_key(&mut m, &["request", "body", "temperature"]),
                    }
                } else {
                    if str_at(&self.raw, "model") != merged {
                        m.insert("model".into(), Value::String(merged));
                    }
                    if nested_num(&self.raw, &["request", "body", "temperature"])
                        != self.temperature
                    {
                        match parse_number_text(&self.temperature) {
                            Some(v) => {
                                set_nested_value(&mut m, &["request", "body", "temperature"], v)
                            }
                            None => remove_nested_key(&mut m, &["request", "body", "temperature"]),
                        }
                    }
                }
            }
        }
        Value::Object(m)
    }
}
