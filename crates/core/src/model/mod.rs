//! Providers / models / agents: the interchange shape every backend converts to.
//!
//! The three row types are the UI's editable view of one config entry; each knows how to read itself out of a raw
//! JSON value and how to write itself back **without disturbing fields the UI does not model**.
//!
//! Modules:
//! - [`schema`] - the opencode v1/v2 dialect split and package-name translation between them.
//! - [`variants`] - reasoning-tier ordering, shared by the UI and the writers.
//! - [`diff`] - the "only write what changed" primitives every row type builds on.
//! - [`agent`] / [`model_row`] / [`provider`] - one row type each.

mod agent;
mod diff;
mod model_row;
mod provider;
mod schema;
mod variants;

pub use agent::AgentRow;
pub use model_row::ModelRow;
pub use provider::ProviderRow;
pub use schema::{package_full_name, package_suffix, OpencodeSchemaVersion};
pub use variants::{order_variant_map, ordered_variants, ordered_variants_text};
