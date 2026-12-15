use crate::util::str_at;
use serde_json::Value;

/// Schema version of opencode-family configs.
///
/// v1 (old) and v2 (new) share concepts under different key names: provider uses `npm`/`options` vs
/// `package`/`settings`; an agent's tiers move from a standalone `variant` key into `model#variant`;
/// temperature moves from the top level into `request.body`; a model's `reasoning`/`tool_call`/
/// `modalities` merge into `capabilities`; `variants` turns from an object into an array. `$schema`
/// is identical in both versions, so only these structural features tell them apart. Writes
/// **follow the target file's** version: given v1, update v1; given v2, update v2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OpencodeSchemaVersion {
    #[default]
    V1,
    V2,
}

impl OpencodeSchemaVersion {
    /// Per-entry sniffing for agents: v2's `model` carries `#variant`, temperature lives in `request.body`.
    pub fn of_agent(v: &Value) -> Self {
        if v.get("request").is_some() || str_at(v, "model").contains('#') {
            Self::V2
        } else {
            Self::V1
        }
    }

    /// Per-entry sniffing for providers: v2 uses `package` / `settings`.
    pub fn of_provider(v: &Value) -> Self {
        if v.get("package").is_some() || v.get("settings").is_some() {
            Self::V2
        } else {
            Self::V1
        }
    }

    /// Per-entry sniffing for models: v2 uses `capabilities`.
    pub fn of_model(v: &Value) -> Self {
        if v.get("capabilities").is_some() {
            Self::V2
        } else {
            Self::V1
        }
    }
}

/// v1 / v2 package-name translation table: the same protocol has different names per version.
const PACKAGE_VERSION_PAIRS: &[(&str, &str)] = &[
    (
        "@ai-sdk/openai-compatible",
        "@opencode/ai/providers/openai-compatible",
    ),
    ("@ai-sdk/anthropic", "@opencode/ai/providers/anthropic"),
    ("@ai-sdk/google", "@opencode/ai/providers/google"),
    ("@ai-sdk/openai", "@opencode/ai/providers/openai"),
    ("@ai-sdk/mistral", "@opencode/ai/providers/mistral"),
];

/// Translate package names by target schema version (v1 `@ai-sdk/*` ↔ v2 `@opencode/ai/providers/*`).
/// Unrecognized names pass through (custom packages are version-independent). The UI dropdown writes
/// v1 package names; they are uniformly translated per the target version before hitting disk.
pub(super) fn translate_package(pkg: &str, schema: OpencodeSchemaVersion) -> String {
    for (v1, v2) in PACKAGE_VERSION_PAIRS {
        match schema {
            OpencodeSchemaVersion::V1 if pkg == *v2 => return (*v1).to_string(),
            OpencodeSchemaVersion::V2 if pkg == *v1 => return (*v2).to_string(),
            _ => {}
        }
    }
    pkg.to_string()
}

/// Package name's last segment: everything after the final `/` (returned as-is when there is none).
///
/// v1 (`@ai-sdk/*`) and v2 (`@opencode/ai/providers/*`) agree on the last segment per protocol (see
/// [`PACKAGE_VERSION_PAIRS`]); the UI dropdown represents both versions with the segment alone.
pub fn package_suffix(pkg: &str) -> &str {
    pkg.rsplit('/').next().unwrap_or(pkg)
}

/// Last segment + target version → full package name. Empty segment returns an empty string.
///
/// Prefixes match [`PACKAGE_VERSION_PAIRS`]: v1 uses `@ai-sdk/`, v2 uses `@opencode/ai/providers/`.
/// After the UI dropdown selects a segment, the full name for the current page's version is assembled
/// here; [`translate_package`] translates once more by the target file's version as a backstop at
/// write time.
pub fn package_full_name(suffix: &str, schema: OpencodeSchemaVersion) -> String {
    if suffix.is_empty() {
        return String::new();
    }
    match schema {
        OpencodeSchemaVersion::V1 => format!("@ai-sdk/{suffix}"),
        OpencodeSchemaVersion::V2 => format!("@opencode/ai/providers/{suffix}"),
    }
}

/// Whether a package name is opencode's default openai compatibility layer (unchecked when the developer role isn't explicitly declared).
/// Covers both spellings: v1 (`@ai-sdk/*`) and v2 (`@opencode/ai/providers/*`).
pub(super) fn is_default_openai_package(pkg: &str) -> bool {
    matches!(
        pkg,
        "" | "@ai-sdk/openai"
            | "@ai-sdk/openai-compatible"
            | "@opencode/ai/providers/openai"
            | "@opencode/ai/providers/openai-compatible"
    )
}
