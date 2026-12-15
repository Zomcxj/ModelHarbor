use super::diff::*;
use super::model_row::*;
use super::schema::*;
use crate::format::ConfigFormat;
use crate::util::{nested_num, nested_str, set_num_opt, set_str, str_at};
use serde_json::{Map, Value};

#[derive(Clone)]
pub struct ProviderRow {
    pub key: String,
    pub description: String,
    pub npm: String,
    pub base_url: String,
    pub api_key: String,
    /// DSH: the credential reference name stored in the main config (apiKeyEnv).
    pub api_key_env: String,
    /// The apiKeyEnv as loaded.
    pub original_api_key_env: String,
    /// The actual key under refs in DSH's sibling `.credentials.yaml`.
    pub api_key_secret: String,
    /// The key as loaded.
    pub original_api_key_secret: String,
    /// The DSH provider's timeoutMs.
    pub dsh_timeout_ms: String,
    /// The DSH provider's retryPolicy.mode.
    pub dsh_retry_mode: String,
    /// The DSH provider's retryPolicy.maxRetries.
    pub dsh_max_retries: String,
    /// The DSH provider parameters as loaded.
    pub original_dsh_timeout_ms: String,
    pub original_dsh_retry_mode: String,
    pub original_dsh_max_retries: String,
    pub timeout: String,
    /// The timeout as loaded (defaults applied).
    pub original_timeout: String,
    pub compat: bool,
    /// pi: compat.requiresReasoningContentOnAssistantMessages;
    /// omp: compat.requiresReasoningContentForAllAssistantTurns (mapped to each other).
    /// Defaults to unchecked when loading opencode/dsh or creating new.
    pub requires_reasoning_content: bool,
    /// The value as loaded, so unmodified same-format entries don't rewrite raw.
    pub original_requires_reasoning_content: bool,
    pub models: Vec<ModelRow>,
    pub new_model: ModelRow,
    /// The format raw belongs to; None = an entry created fresh in the current page.
    pub source_format: Option<ConfigFormat>,
    /// The source file's opencode schema version: decides the write-back shape.
    pub schema: OpencodeSchemaVersion,
    pub raw: Value,
    pub pi_api: String,
    /// QwenCode-specific: the entry's provider id inside `modelProviders` (the map key).
    ///
    /// QwenCode's structure is `modelProviders[<pid>] = [<model entries>, ...]`; one pid may carry several
    /// entries, each carrying its own `baseUrl` / `envKey`. The UI models "one entry = one card"; `key`
    /// stores only the entry's own `id`, and this field records which pid it belongs to.
    pub qwen_pid: String,
}

impl Default for ProviderRow {
    fn default() -> Self {
        Self::new()
    }
}

impl ProviderRow {
    pub fn from(key: &str, v: &Value) -> Self {
        let schema = OpencodeSchemaVersion::of_provider(v);
        // v1: npm / options; v2: package / settings. Different key names, same semantics —
        // read uniformly into internal fields.
        let (pkg_key, opt_key) = match schema {
            OpencodeSchemaVersion::V1 => ("npm", "options"),
            OpencodeSchemaVersion::V2 => ("package", "settings"),
        };
        let npm = str_at(v, pkg_key).to_string();
        let models = v
            .get("models")
            .and_then(|x| x.as_object())
            .map(|o| o.iter().map(|(k, mv)| ModelRow::from(k, mv)).collect())
            .unwrap_or_default();
        let compat = v
            .get("compat")
            .and_then(|c| c.get("supportsDeveloperRole"))
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| {
                // opencode's default package equals @ai-sdk/openai (chat/completions);
                // unchecked when the developer role isn't explicitly declared.
                !is_default_openai_package(&npm)
            });
        let row = Self {
            key: key.to_string(),
            description: str_at(v, "description").to_string(),
            npm,
            base_url: nested_str(v, &[opt_key, "baseURL"]).to_string(),
            api_key: nested_str(v, &[opt_key, "apiKey"]).to_string(),
            api_key_env: String::new(),
            original_api_key_env: String::new(),
            api_key_secret: String::new(),
            original_api_key_secret: String::new(),
            // Saving cross-format to DSH writes the default timeoutMs; unmodified same-format saves don't.
            dsh_timeout_ms: "180000".into(),
            dsh_retry_mode: "normal".into(),
            dsh_max_retries: String::new(),
            original_dsh_timeout_ms: "180000".into(),
            original_dsh_retry_mode: "normal".into(),
            original_dsh_max_retries: String::new(),
            timeout: {
                let t = nested_num(v, &[opt_key, "timeout"]);
                if t.is_empty() {
                    "180000".to_string()
                } else {
                    t
                }
            },
            original_timeout: {
                let t = nested_num(v, &[opt_key, "timeout"]);
                if t.is_empty() {
                    "180000".to_string()
                } else {
                    t
                }
            },
            compat,
            // opencode has no such field: unchecked by default.
            requires_reasoning_content: false,
            original_requires_reasoning_content: false,
            models,
            new_model: ModelRow::new(),
            source_format: Some(ConfigFormat::Opencode),
            schema,
            raw: v.clone(),
            pi_api: String::new(),
            qwen_pid: String::new(),
        };
        // opencode's anthropic-messages requires /v1: completed at load so display and disk agree.
        let api = row.effective_api();
        let base_url = crate::convert::with_v1_for_messages(&api, &row.base_url);
        Self { base_url, ..row }
    }

    /// The effective api (wire protocol). UI display, disk writes, and latency tests share one priority:
    /// 1. npm non-empty → derive from the npm package;
    /// 2. pi_api non-empty → use directly (if written as an `@ai-sdk/...` package name by mistake, interpret as npm and self-heal);
    /// 3. the api in the original file (raw) → keep;
    /// 4. none → the default compatibility layer openai-completions.
    pub fn effective_api(&self) -> String {
        if !self.npm.is_empty() {
            // The npm field may hold a v1 package name or a v2 package name; map uniformly.
            return crate::convert::package_or_npm_to_api(&self.npm);
        }
        let api = self.pi_api.trim();
        if !api.is_empty() {
            return if api.starts_with("@ai-sdk/") {
                crate::convert::npm_to_api(api)
            } else {
                api.to_string()
            };
        }
        let raw_api = str_at(&self.raw, "api");
        if !raw_api.is_empty() {
            return raw_api.to_string();
        }
        "openai-completions".to_string()
    }

    /// Whether a protocol was explicitly set (npm or api has a value); decides whether the dropdown shows "(none)" or a protocol name.
    pub fn has_explicit_api(&self) -> bool {
        !self.npm.is_empty() || !self.pi_api.is_empty() || !str_at(&self.raw, "api").is_empty()
    }

    /// Selecting "(none)" (protocol unset): clears npm / pi_api and erases the api in raw.
    pub fn clear_api(&mut self) {
        self.npm.clear();
        self.pi_api.clear();
        if let Value::Object(m) = &mut self.raw {
            m.remove("api");
        }
    }

    pub fn new() -> Self {
        Self {
            key: String::new(),
            description: String::new(),
            npm: String::new(),
            base_url: String::new(),
            api_key: String::new(),
            api_key_env: String::new(),
            original_api_key_env: String::new(),
            api_key_secret: String::new(),
            original_api_key_secret: String::new(),
            // Defaults for a new provider: written into the target file on cross-format saves too.
            dsh_timeout_ms: "180000".into(),
            dsh_retry_mode: "normal".into(),
            dsh_max_retries: String::new(),
            original_dsh_timeout_ms: "180000".into(),
            original_dsh_retry_mode: "normal".into(),
            original_dsh_max_retries: String::new(),
            timeout: "180000".into(),
            original_timeout: "".into(),
            compat: false,
            requires_reasoning_content: false,
            original_requires_reasoning_content: false,
            models: Vec::new(),
            new_model: ModelRow::new(),
            source_format: None,
            schema: OpencodeSchemaVersion::default(),
            raw: Value::Object(Map::new()),
            pi_api: String::new(),
            qwen_pid: String::new(),
        }
    }

    pub fn to_value(&self) -> Value {
        self.to_value_as(self.schema)
    }

    /// Write out per the target schema version: v1 uses npm / options, v2 uses package / settings.
    /// Package names translate per the target version (the UI dropdown writes v1 names); same-version writes
    /// are incremental; cross-version / cross-format counts as conversion.
    pub fn to_value_as(&self, schema: OpencodeSchemaVersion) -> Value {
        // pi/omp/DSH sources are built fresh; opencode-family sources use raw as the base and
        // update only provider fields that changed.
        let convert_dialect = self
            .source_format
            .is_some_and(|format| !format.is_opencode_family());
        let cross = convert_dialect || self.schema != schema;
        let mut m = if convert_dialect {
            Map::new()
        } else {
            self.raw.as_object().cloned().unwrap_or_default()
        };
        let (pkg_key, opt_key) = match schema {
            OpencodeSchemaVersion::V1 => ("npm", "options"),
            OpencodeSchemaVersion::V2 => ("package", "settings"),
        };
        // Cross-version: clear source-version keys, rewrite in the target shape.
        if cross {
            match schema {
                OpencodeSchemaVersion::V1 => {
                    m.remove("package");
                    m.remove("settings");
                }
                OpencodeSchemaVersion::V2 => {
                    m.remove("npm");
                    m.remove("options");
                }
            }
            set_str(&mut m, "description", &self.description);
        } else {
            set_changed_str(&mut m, &self.raw, "description", &self.description);
        }
        let pkg = translate_package(&self.npm, schema);
        if cross {
            set_str(&mut m, pkg_key, &pkg);
        } else {
            set_changed_str(&mut m, &self.raw, pkg_key, &pkg);
        }
        let base_changed =
            cross || changed_nested_str(&self.raw, &[opt_key, "baseURL"], &self.base_url);
        let key_changed =
            cross || changed_nested_str(&self.raw, &[opt_key, "apiKey"], &self.api_key);
        let timeout_changed = cross || self.timeout != self.original_timeout;
        if base_changed || key_changed || timeout_changed {
            let mut options = m
                .get(opt_key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if base_changed {
                // opencode's anthropic-messages requires /v1.
                let api = self.effective_api();
                let base_url = crate::convert::with_v1_for_messages(&api, &self.base_url);
                set_str(&mut options, "baseURL", &base_url);
            }
            if key_changed {
                set_str(&mut options, "apiKey", &self.api_key);
            }
            if timeout_changed {
                set_num_opt(&mut options, "timeout", &self.timeout);
            }
            if options.is_empty() {
                m.remove(opt_key);
            } else {
                m.insert(opt_key.into(), Value::Object(options));
            }
        }
        let mut models = Map::new();
        for mdl in &self.models {
            models.insert(mdl.id.clone(), mdl.to_value_as(schema));
        }
        m.insert("models".into(), Value::Object(models));
        Value::Object(m)
    }
}
