//! What a waiting Commit waits for, for its button's tooltip ("Waiting for: Create stash"), as
//! Activity names it for Pull, Push, Fetch and Sync (`activity_view::busy_tip`).
use super::*;

/// The name of the running scheduler request `key`, as the user knows the action: this
/// editor's own requests by their `label`, others by the action their key names.
pub(super) fn holder_name(record: &shovel_core::scheduler::Record, own: Option<&'static str>) -> String {
    let key = &record.key;
    let label = if let Some(label) = own {
        label
    } else if record.is_automatic_fetch() {
        "RustAutomaticFetch"
    } else if let Some(kind) = key.strip_prefix("network:") {
        match kind.split(':').next() {
            Some("Fetch") => "ActionTitleFetch",
            Some("Pull") => "ActionTitlePull",
            Some("Push") => "ActionTitlePush",
            Some("Sync") => "Sync",
            _ => "CommitWaitingOther",
        }
    } else if key.starts_with("stash:Create") {
        "ActionTitleStashCreate"
    } else if key.starts_with("stash:Apply") {
        if key.contains("pop: true") { "ActionTitleStashPop" } else { "ActionTitleStashApply" }
    } else if key.starts_with("stash:Drop") {
        "ActionTitleStashDrop"
    } else if key.starts_with("create:") {
        "ActionTitleNewBranch"
    } else if key.starts_with("checkout:") {
        "ActionTitleSwitchBranch"
    } else {
        "CommitWaitingOther"
    };
    text(label).trim_end_matches('…').trim_end().to_owned()
}
