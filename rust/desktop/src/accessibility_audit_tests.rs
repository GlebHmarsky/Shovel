//! Screen-reader audit of the main window's scenes: walks the AccessKit tree of each and
//! lists every interactive node a screen reader cannot use. A control must have a name
//! that says what it is (not a bare glyph, an ellipsis or only a commit hash), toggles
//! report their checked state, tabs and list rows their selection, and controls that sit
//! side by side never share a name.
use super::*;
use crate::screenshot_scenes as scenes;
use crate::screenshots::{Shot, VARIANTS, WINDOW};
use egui::accesskit::{Action, Node, NodeId, Role};
use std::collections::HashMap;

/// Roles a person operates. Other nodes count when they take a click or focus.
fn interactive_role(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::DefaultButton
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Tab
            | Role::ListItem
            | Role::ListBoxOption
            | Role::TreeItem
            | Role::Row
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::Slider
            | Role::SpinButton
            | Role::ComboBox
            | Role::Link
    )
}

fn interactive(node: &Node) -> bool {
    !matches!(node.role(), Role::Window | Role::ScrollView | Role::ScrollBar)
        && (interactive_role(node.role()) || node.supports_action(Action::Click) || node.supports_action(Action::Focus))
}

/// A name a screen reader can say: some letters or digits, and more than a commit hash.
fn meaningless(name: &str) -> bool {
    let name = name.trim();
    let hash = name.len() >= 7 && name.chars().all(|c| c.is_ascii_hexdigit());
    hash || !name.chars().any(char::is_alphanumeric)
}

/// The name a screen reader reads: the node's label, else the labels or values of the
/// nodes it is labelled by.
fn name(node: &Node, nodes: &HashMap<NodeId, &Node>) -> String {
    // egui puts a label's text in its value.
    if let Some(label) = node.label().or(node.value().filter(|_| node.role() == Role::Label)) {
        return label.to_owned();
    }
    node.labelled_by()
        .iter()
        .filter_map(|id| nodes.get(id))
        .filter_map(|other| other.label().or(other.value()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The allowlist: the title bar egui draws over a viewport it embeds in the parent window,
/// which only headless tests do. A real Commit window has its native caption instead.
fn embedded_title_bar(id: NodeId, node: &Node, parents: &HashMap<NodeId, (NodeId, &Node)>) -> bool {
    let top = |node: &Node| node.bounds().map(|b| b.y0);
    let mut ancestor = parents.get(&id);
    while let Some((above, window)) = ancestor {
        if window.role() == Role::Window {
            return node.role() == Role::Unknown && top(window) == top(node);
        }
        ancestor = parents.get(above);
    }
    false
}

/// Every problem in one scene's tree, as "role name: why" lines.
fn audit(scene: &str, shot: &mut Shot) -> Vec<String> {
    shot.paint(vec![]);
    let tree = shot.tree();
    let nodes: HashMap<NodeId, &Node> = tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let parents: HashMap<NodeId, (NodeId, &Node)> = tree
        .nodes
        .iter()
        .flat_map(|(id, parent)| parent.children().iter().map(move |child| (*child, (*id, parent))))
        .collect();
    let mut problems = vec![];
    for (id, node) in &tree.nodes {
        if !interactive(node) || embedded_title_bar(*id, node, &parents) {
            continue;
        }
        let role = node.role();
        let name = name(node, &nodes);
        let what = format!("{scene}: {role:?} {name:?}");
        if meaningless(&name) {
            let parent = parents.get(id).map(|(_, parent)| (parent.role(), parent.bounds()));
            problems.push(format!("{what} has no usable name (at {:?}, in {parent:?})", node.bounds()));
        }
        if matches!(role, Role::CheckBox | Role::Switch | Role::MenuItemCheckBox) && node.toggled().is_none() {
            problems.push(format!("{what} does not report checked"));
        }
        if matches!(role, Role::RadioButton | Role::MenuItemRadio) && node.toggled().is_none() && node.is_selected().is_none() {
            problems.push(format!("{what} does not report selected"));
        }
        // Tabs and list or tree rows are selected, not pressed like a toggle button.
        if matches!(role, Role::Tab | Role::ListItem | Role::TreeItem) && (node.is_selected().is_none() || node.toggled().is_some()) {
            problems.push(format!("{what} reports {:?} instead of selected", node.toggled()));
        }
    }
    // Controls of one kind side by side must not read the same: rows that share a title
    // (two automatic fetches) differ in the value read after it (their result).
    for (_, parent) in &tree.nodes {
        let mut seen: HashMap<(Role, String, Option<&str>), usize> = HashMap::new();
        for child in parent.children().iter().filter_map(|id| nodes.get(id)) {
            if interactive(child) {
                *seen.entry((child.role(), name(child, &nodes), child.value())).or_default() += 1;
            }
        }
        for ((role, name, _), count) in seen {
            if count > 1 && !meaningless(&name) {
                problems.push(format!("{scene}: {count} {role:?} siblings all read {name:?}"));
            }
        }
    }
    problems.sort();
    problems.dedup();
    problems
}

/// Every interactive node in one scene, for reading the audit by eye.
fn inventory(scene: &str, shot: &mut Shot) -> Vec<String> {
    shot.paint(vec![]);
    let tree = shot.tree();
    let nodes: HashMap<NodeId, &Node> = tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    tree.nodes
        .iter()
        .filter(|(_, node)| interactive(node))
        .map(|(_, node)| {
            format!(
                "{scene}: {:?} {:?}{} toggled={:?} selected={:?} at {:?}",
                node.role(),
                name(node, &nodes),
                if node.label().is_some() && node.label() == node.description() { " (named by its tooltip)" } else { "" },
                node.toggled(),
                node.is_selected(),
                node.bounds().map(|b| (b.x0 as i32, b.y0 as i32, b.x1 as i32, b.y1 as i32))
            )
        })
        .collect()
}

type Build = fn(&mut Shot);

/// The audited scenes: History, Local Changes, Activity, context menus, Settings, the Fetch
/// and Pull forms, the Commit window, the rebase editor and the conflict summary.
const AUDITED: &[(&str, Build)] = &[
    ("history", scenes::history),
    ("history-row-menu", scenes::history_row_menu),
    ("local-changes", scenes::local_changes),
    ("local-changes-file-menu", scenes::local_changes_file_menu),
    ("activity", scenes::activity),
    ("settings", scenes::settings),
    ("fetch-dialog", scenes::fetch_dialog),
    ("pull-dialog", scenes::pull_dialog),
    ("commit-window", scenes::commit_window),
    ("rebase-editor", scenes::rebase_editor),
    ("conflict", scenes::conflict),
];

#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow tier: cargo test --features slow-tests")]
fn every_interactive_control_in_the_main_scenes_has_a_screen_reader_name_and_state() {
    // SHOVEL_AUDIT_SCENE picks scenes by name; SHOVEL_AUDIT_DUMP prints every interactive node.
    let dump = std::env::var_os("SHOVEL_AUDIT_DUMP").is_some();
    let only = std::env::var("SHOVEL_AUDIT_SCENE").unwrap_or_default();
    let scenes: Vec<_> = AUDITED.iter().filter(|(scene, _)| scene.contains(only.as_str())).collect();
    // Scenes build their repositories and wait on Git: three at a time.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut problems: Vec<String> = thread::scope(|scope| {
        let workers: Vec<_> = (0..3)
            .map(|_| {
                scope.spawn(|| {
                    let mut found = vec![];
                    while let Some((scene, build)) = scenes.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        let mut shot = Shot::new(VARIANTS[0], WINDOW);
                        shot.settle();
                        build(&mut shot);
                        shot.settle();
                        if dump {
                            println!("{}", inventory(scene, &mut shot).join("\n"));
                        }
                        found.extend(audit(scene, &mut shot));
                    }
                    found
                })
            })
            .collect();
        workers.into_iter().flat_map(|worker| worker.join().unwrap()).collect()
    });
    problems.sort();
    assert!(problems.is_empty(), "{} accessibility problems:\n{}", problems.len(), problems.join("\n"));
}
