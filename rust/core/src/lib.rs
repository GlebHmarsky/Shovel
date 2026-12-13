//! Application contracts shared by the Rust desktop UI, helper and verifier.
mod atomic_file;
#[cfg(windows)]
pub mod authentication;
#[cfg(windows)]
pub mod branches;
#[cfg(windows)]
pub mod conflict_text;
#[cfg(windows)]
pub mod conflicts;
#[cfg(windows)]
pub mod diff;
#[cfg(windows)]
pub mod drafts;
#[cfg(windows)]
pub mod file_rules;
#[cfg(windows)]
pub mod file_history;
#[cfg(windows)]
mod file_tools;
#[cfg(windows)]
pub mod files;
#[cfg(windows)]
pub mod git;
pub mod graph;
#[cfg(windows)]
pub mod history_actions;
#[cfg(windows)]
pub mod history_cache;
#[cfg(windows)]
pub mod history_filter;
#[cfg(windows)]
pub mod history_index;
#[cfg(windows)]
pub mod history_stream;
#[cfg(windows)]
pub mod historical;
#[cfg(windows)]
pub mod identity;
#[cfg(windows)]
pub mod in_use;
#[cfg(windows)]
mod index_file;
#[cfg(windows)]
pub mod index_lock;
#[cfg(windows)]
pub mod image_bytes;
#[cfg(windows)]
pub mod initialization;
#[cfg(windows)]
pub mod cloning;
#[cfg(windows)]
pub mod divergence;
#[cfg(windows)]
pub mod force_push;
#[cfg(windows)]
mod lfs;
#[cfg(windows)]
pub mod lfs_prune;
#[cfg(windows)]
mod line_staging;
#[cfg(windows)]
pub mod network;
pub mod object_id;
#[cfg(windows)]
pub mod operation;
#[cfg(windows)]
pub mod patches;
#[cfg(windows)]
pub mod process;
#[cfg(windows)]
pub mod rebase_plan;
#[cfg(windows)]
pub mod recovery;
#[cfg(windows)]
pub mod reflog;
#[cfg(windows)]
pub mod remotes;
#[cfg(windows)]
pub mod repository_actions;
pub mod scheduler;
#[cfg(windows)]
pub mod sidebar;
#[cfg(windows)]
pub mod submodules;
#[cfg(windows)]
mod selected_stash;
pub mod settings;
#[cfg(windows)]
pub mod stashes;
#[cfg(windows)]
pub mod sync;
pub mod updates;
#[cfg(windows)]
pub mod working;
#[cfg(windows)]
pub mod worktrees;
#[cfg(windows)]
pub mod case;
