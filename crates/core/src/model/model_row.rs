use super::diff::*;
use super::schema::*;
use super::variants::*;
use crate::format::ConfigFormat;
use crate::util::{bool_at, nested_list_str, nested_num, set_num_opt, set_str, str_at};
use serde_json::{Map, Value};

#[derive(Clone)]
pub struct ModelRow {
    pub id: String,
    pub name: String,
    pub reasoning: bool,
    pub tool_call: bool,
    pub store: bool,
    /// WorkBuddy-specific: disabled models are not written to the config (skipped whole at save time).
    ///
    /// Same id dedupes globally; the UI allows only one enabled (toggles are mutually exclusive); `id` is the
    /// model name sent upstream — no renaming for dedup.
    pub disabled: bool,
    pub context: String,
    pub output: String,
    pub modalities_input: String,
    pub modalities_output: String,
    pub variants: String,
    /// The reasoning tiers as loaded.
    pub original_variants: String,
    /// The format raw belongs to; None = an entry created fresh in the current page.
    pub source_format: Option<ConfigFormat>,
    /// The source file's opencode schema version: decides the write-back shape.
    pub schema: OpencodeSchemaVersion,
    pub raw: Value,
    /// KimiCode-specific: the model's table key inside the top-level `[models."<alias>"]` table.
    ///
    /// Kimi keeps models in a global table keyed by alias, while the `model` field inside is the wire id sent
    /// upstream — the two may differ. `id` holds only the wire id (what the UI displays and sends); the alias
    /// is stored separately here and used as the table key at write-back. New models default alias = `id`.
    pub kimi_alias: String,
}

impl Default for ModelRow {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelRow {
    pub fn from(id: &str, v: &Value) -> Self {
        let schema = OpencodeSchemaVersion::of_model(v);
        let (variants, store, reasoning, tool_call, modalities_input, modalities_output) =
            match schema {
                OpencodeSchemaVersion::V1 => {
                    let variants = v
                        .get("variants")
                        .map(|val| {
                            if let Some(obj) = val.as_object() {
                                obj.keys().cloned().collect::<Vec<_>>().join(", ")
                            } else {
                                String::new()
                            }
                        })
                        .unwrap_or_default();
                    let store = v
                        .get("options")
                        .and_then(|o| o.get("store"))
                        .and_then(|s| s.as_bool())
                        .unwrap_or(false);
                    (
                        variants,
                        store,
                        bool_at(v, "reasoning"),
                        bool_at(v, "tool_call"),
                        nested_list_str(v, &["modalities", "input"]),
                        nested_list_str(v, &["modalities", "output"]),
                    )
                }
                // v2: tool_call / modalities fold into capabilities, variants becomes an array,
                // store moves to body; there is no reasoning key.
                OpencodeSchemaVersion::V2 => {
                    let variants = v
                        .get("variants")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|item| item.get("id").and_then(Value::as_str))
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    let store = v
                        .get("body")
                        .and_then(|b| b.get("store"))
                        .and_then(|s| s.as_bool())
                        .unwrap_or(false);
                    let tool_call = v
                        .get("capabilities")
                        .and_then(|c| c.get("tools"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    (
                        variants,
                        store,
                        // v2 has no reasoning key: treated as checked by default (user decision).
                        // Not written back to v2 (see apply_identity's V2 branch); crossing to a v1 target writes reasoning: true.
                        true,
                        tool_call,
                        nested_list_str(v, &["capabilities", "input"]),
                        nested_list_str(v, &["capabilities", "output"]),
                    )
                }
            };
        Self {
            id: id.to_string(),
            name: str_at(v, "name").to_string(),
            reasoning,
            tool_call,
            store,
            disabled: bool_at(v, "disabled"),
            context: nested_num(v, &["limit", "context"]),
            output: nested_num(v, &["limit", "output"]),
            modalities_input,
            modalities_output,
            original_variants: variants.clone(),
            variants,
            source_format: Some(ConfigFormat::Opencode),
            schema,
            raw: v.clone(),
            kimi_alias: String::new(),
        }
    }

    pub fn new() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            // Defaults for a new model: reasoning and tool calls on, common context/output caps, input/output
            // modalities, and reasoning tiers prefilled.
            reasoning: true,
            tool_call: true,
            store: false,
            // New models are enabled by default; `disabled` is set explicitly only by the WorkBuddy page's toggle.
            disabled: false,
            context: "262000".into(),
            output: "131000".into(),
            modalities_input: "text, image".into(),
            modalities_output: "text".into(),
            variants: "medium, high, xhigh, max".into(),
            original_variants: String::new(),
            source_format: None,
            schema: OpencodeSchemaVersion::default(),
            raw: Value::Object(Map::new()),
            kimi_alias: String::new(),
        }
    }

    pub fn to_value(&self) -> Value {
        self.to_value_as(self.schema)
    }

    /// Write out per the target schema version. Same version = incremental write (only changed fields; raw
    /// key order and untouched content preserved); cross-version / cross-format = conversion: rewrite fully
    /// in the target shape.
    pub fn to_value_as(&self, schema: OpencodeSchemaVersion) -> Value {
        // pi/omp/DSH sources build from a clean object; opencode-family sources use raw as the base and
        // update only the fields the UI actually changed.
        let convert_dialect = self
            .source_format
            .is_some_and(|format| !format.is_opencode_family());
        let cross = convert_dialect || self.schema != schema;
        let raw_empty = raw_object_is_empty(&self.raw);
        let mut m = if convert_dialect {
            Map::new()
        } else {
            self.raw.as_object().cloned().unwrap_or_default()
        };
        // Cross-version: clear source-version keys, rewrite in the target shape.
        if cross {
            match schema {
                OpencodeSchemaVersion::V1 => {
                    m.remove("capabilities");
                    m.remove("body");
                }
                OpencodeSchemaVersion::V2 => {
                    m.remove("reasoning");
                    m.remove("tool_call");
                    m.remove("modalities");
                    m.remove("options");
                }
            }
        }

        self.apply_identity(&mut m, cross, schema);
        self.apply_store(&mut m, cross, raw_empty, schema);
        self.apply_limits(&mut m, cross);
        self.apply_modalities(&mut m, cross, schema);
        self.apply_variants(&mut m, cross, schema);

        // New models / conversion writes emit opencode's conventional key order;
        // models with existing raw in the same version keep their original key order.
        if cross || raw_empty {
            m = canonical_model_order(m, schema);
        }
        Value::Object(m)
    }

    /// Name and identity switches (v1: reasoning / tool_call; v2: capabilities.tools).
    fn apply_identity(
        &self,
        m: &mut Map<String, Value>,
        cross: bool,
        schema: OpencodeSchemaVersion,
    ) {
        if cross {
            set_str(m, "name", &self.name);
        } else {
            set_changed_str(m, &self.raw, "name", &self.name);
        }
        match schema {
            OpencodeSchemaVersion::V1 => {
                if cross {
                    // reasoning/tool_call are opencode-only controls: cross-format sources don't inherit defaults,
                    // but an explicit check on the opencode page still writes them.
                    if self.reasoning {
                        m.insert("reasoning".into(), true.into());
                    }
                    if self.tool_call {
                        m.insert("tool_call".into(), true.into());
                    }
                } else {
                    if changed_bool(&self.raw, "reasoning", self.reasoning) {
                        m.insert("reasoning".into(), self.reasoning.into());
                    }
                    if changed_bool(&self.raw, "tool_call", self.tool_call) {
                        m.insert("tool_call".into(), self.tool_call.into());
                    }
                }
            }
            OpencodeSchemaVersion::V2 => {
                // v2 has no reasoning; tool_call sits at capabilities.tools.
                let tools_changed =
                    changed_nested_bool(&self.raw, &["capabilities", "tools"], self.tool_call);
                if cross {
                    // Same policy as the v1 conversion branch: created only when explicitly checked.
                    if self.tool_call {
                        set_capability(m, "tools", self.tool_call.into());
                    }
                } else if tools_changed {
                    set_capability(m, "tools", self.tool_call.into());
                }
            }
        }
    }

    /// Storage switch (v1: options.store; v2: body.store).
    /// New models (empty raw) write false like existing configs; existing models write only on change.
    fn apply_store(
        &self,
        m: &mut Map<String, Value>,
        cross: bool,
        raw_empty: bool,
        schema: OpencodeSchemaVersion,
    ) {
        // store's location in raw follows the source version; the write-out location follows the target version.
        let raw_store = match self.schema {
            OpencodeSchemaVersion::V1 => self.raw.get("options"),
            OpencodeSchemaVersion::V2 => self.raw.get("body"),
        }
        .and_then(|o| o.get("store"))
        .and_then(Value::as_bool);
        let parent_key = match schema {
            OpencodeSchemaVersion::V1 => "options",
            OpencodeSchemaVersion::V2 => "body",
        };
        if !cross && raw_store == Some(self.store) {
            return;
        }
        if self.store {
            let mut parent = m
                .get(parent_key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            parent.insert("store".into(), true.into());
            m.insert(parent_key.into(), Value::Object(parent));
        } else if raw_empty && !cross {
            let mut parent = Map::new();
            parent.insert("store".into(), Value::Bool(false));
            m.insert(parent_key.into(), Value::Object(parent));
        } else if let Some(parent) = m.get_mut(parent_key).and_then(Value::as_object_mut) {
            parent.remove("store");
            if parent.is_empty() {
                m.remove(parent_key);
            }
        }
    }

    /// `limit.context` / `limit.output`.
    fn apply_limits(&self, m: &mut Map<String, Value>, cross: bool) {
        let context_changed =
            cross || changed_nested_num(&self.raw, &["limit", "context"], &self.context);
        let output_changed =
            cross || changed_nested_num(&self.raw, &["limit", "output"], &self.output);
        if !context_changed && !output_changed {
            return;
        }
        let mut limit = m
            .get("limit")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if context_changed {
            set_num_opt(&mut limit, "context", &self.context);
        }
        if output_changed {
            set_num_opt(&mut limit, "output", &self.output);
        }
        if limit.is_empty() {
            m.remove("limit");
        } else {
            m.insert("limit".into(), Value::Object(limit));
        }
    }

    /// Modality lists (v1: modalities.input/output; v2: capabilities.input/output).
    fn apply_modalities(
        &self,
        m: &mut Map<String, Value>,
        cross: bool,
        schema: OpencodeSchemaVersion,
    ) {
        let parent = match schema {
            OpencodeSchemaVersion::V1 => "modalities",
            OpencodeSchemaVersion::V2 => "capabilities",
        };
        let input_changed =
            cross || changed_list(&self.raw, &[parent, "input"], &self.modalities_input);
        let output_changed =
            cross || changed_list(&self.raw, &[parent, "output"], &self.modalities_output);
        if !input_changed && !output_changed {
            return;
        }
        let mut target = m
            .get(parent)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        set_list(&mut target, "input", input_changed, &self.modalities_input);
        set_list(
            &mut target,
            "output",
            output_changed,
            &self.modalities_output,
        );
        if target.is_empty() {
            m.remove(parent);
        } else {
            m.insert(parent.into(), Value::Object(target));
        }
    }

    /// `variants`: written in canonical order, preserving each tier's original content from raw
    /// (v1's object keys ↔ v2's array `id`s).
    fn apply_variants(
        &self,
        m: &mut Map<String, Value>,
        cross: bool,
        schema: OpencodeSchemaVersion,
    ) {
        match schema {
            OpencodeSchemaVersion::V1 => {
                let raw_names = self
                    .raw
                    .get("variants")
                    .and_then(Value::as_object)
                    .map(|v| v.keys().cloned().collect::<Vec<_>>().join(", "))
                    .unwrap_or_default();
                if !cross && self.variants == raw_names {
                    return;
                }
                if self.variants.trim().is_empty() {
                    m.remove("variants");
                    return;
                }
                let raw_variants = m
                    .get("variants")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let variants_map: Map<String, Value> = ordered_variants_text(&self.variants)
                    .into_iter()
                    .map(|name| {
                        let value = raw_variants
                            .get(&name)
                            .cloned()
                            .unwrap_or_else(|| Value::Object(Map::new()));
                        (name, value)
                    })
                    .collect();
                m.insert("variants".into(), Value::Object(variants_map));
            }
            OpencodeSchemaVersion::V2 => {
                // v2: variants is a `[{id}]` array; same-named entries' original content in raw is preserved.
                let raw_names = self
                    .raw
                    .get("variants")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| item.get("id").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                if !cross && self.variants == raw_names {
                    return;
                }
                if self.variants.trim().is_empty() {
                    m.remove("variants");
                    return;
                }
                let raw_items: Vec<Value> = m
                    .get("variants")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let items: Vec<Value> = ordered_variants_text(&self.variants)
                    .into_iter()
                    .map(|name| {
                        raw_items
                            .iter()
                            .find(|item| {
                                item.get("id").and_then(Value::as_str) == Some(name.as_str())
                            })
                            .cloned()
                            .unwrap_or_else(|| {
                                let mut obj = Map::new();
                                obj.insert("id".into(), Value::String(name));
                                Value::Object(obj)
                            })
                    })
                    .collect();
                m.insert("variants".into(), Value::Array(items));
            }
        }
    }
}

/// opencode models' conventional key order (unlisted keys are appended in original order).
pub(super) const MODEL_KEY_ORDER: &[&str] = &[
    "name",
    "modalities",
    "reasoning",
    "tool_call",
    "limit",
    "options",
    "variants",
];

/// Conventional key order for the v2 shape.
pub(super) const MODEL_KEY_ORDER_V2: &[&str] =
    &["name", "capabilities", "limit", "body", "variants"];

pub(super) fn canonical_model_order(
    m: Map<String, Value>,
    schema: OpencodeSchemaVersion,
) -> Map<String, Value> {
    let order: &[&str] = match schema {
        OpencodeSchemaVersion::V1 => MODEL_KEY_ORDER,
        OpencodeSchemaVersion::V2 => MODEL_KEY_ORDER_V2,
    };
    let mut out = Map::new();
    for key in order {
        if let Some(value) = m.get(*key) {
            out.insert((*key).to_string(), value.clone());
        }
    }
    for (key, value) in m {
        if !order.contains(&key.as_str()) {
            out.insert(key, value);
        }
    }
    out
}
