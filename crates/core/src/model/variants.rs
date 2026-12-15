use serde_json::{Map, Value};

/// Canonical order of reasoning tiers (union across dialects): writes sort by this.
const VARIANT_ORDER: &[&str] = &[
    "off", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// Order tier names by canonical order (uncollected custom tiers keep relative order, sorted last).
pub fn ordered_variants<'a, I>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut list: Vec<String> = names
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    list.sort_by_key(|name| {
        VARIANT_ORDER
            .iter()
            .position(|known| known == name)
            .unwrap_or(VARIANT_ORDER.len())
    });
    list
}

/// Parse comma-separated tier text and return it in canonical order.
pub fn ordered_variants_text(text: &str) -> Vec<String> {
    ordered_variants(text.split(','))
}

/// Rebuild a mapping in canonical tier order (keys are tier names, values that tier's mapping details).
pub fn order_variant_map(map: &Map<String, Value>) -> Map<String, Value> {
    ordered_variants(map.keys().map(String::as_str))
        .into_iter()
        .filter_map(|key| map.get(&key).cloned().map(|value| (key, value)))
        .collect()
}
