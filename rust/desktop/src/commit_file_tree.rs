//! Row models for the Local Changes file panes. A view mode turns the cached status
//! snapshot into rows once per snapshot, mode and filter, never per frame. Collapsing a
//! folder only re-flattens the rows already built.
use shovel_core::working::{Change, Group};
use std::ops::Range;

/// How the Local Changes file panes lay out their files. A new mode adds a variant, an id
/// in `shovel_core::settings::COMMIT_FILE_VIEWS`, a label and its arm in [`build`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ViewMode {
    /// Unstaged and Staged panes with one row per file, sorted by path.
    #[default]
    List,
    /// The same panes as folders that collapse and expand, with files nested under them.
    Tree,
    /// One pane with every changed path once, each row marked with its staged state.
    Combined,
}
impl ViewMode {
    pub const ALL: [Self; 3] = [Self::List, Self::Tree, Self::Combined];
    pub fn id(self) -> &'static str {
        shovel_core::settings::COMMIT_FILE_VIEWS[self as usize]
    }
    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|mode| mode.id() == id).unwrap_or_default()
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::List => "CommitViewList",
            Self::Tree => "CommitViewTree",
            Self::Combined => "CommitViewCombined",
        }
    }
    pub fn panes(self) -> &'static [Pane] {
        match self {
            Self::Combined => &[Pane::Combined],
            Self::List | Self::Tree => &[Pane::Unstaged, Pane::Staged],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Pane {
    Unstaged,
    Staged,
    Combined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// The Conflicted heading and its visible file count.
    Heading(Group, usize),
    /// A file, by index into the snapshot. In the combined list `partner` is the same
    /// path's staged entry when `entry` is its working-tree side.
    File { entry: usize, partner: Option<usize>, depth: u16 },
    Folder { folder: usize, depth: u16, expanded: bool },
}
impl Row {
    pub fn depth(self) -> u16 {
        match self {
            Self::Heading(..) => 0,
            Self::File { depth, .. } | Self::Folder { depth, .. } => depth,
        }
    }
}

pub(crate) struct Folder {
    /// Full folder path, the key that keeps it collapsed across refreshes.
    pub path: String,
    /// What the row shows: folders holding only one folder merge, as in `a/b/c`.
    pub label: String,
    /// 0 for the Conflicted section, 1 for the files below it.
    pub section: u8,
    /// This folder's files, as a range of [`PaneModel::members`].
    members: Range<usize>,
    /// Index in [`PaneModel::all`] after this folder's last descendant.
    end: usize,
}

pub(crate) struct PaneModel {
    pub pane: Pane,
    /// The rows on screen: every row of [`Self::all`] outside a collapsed folder.
    pub rows: Vec<Row>,
    /// Each visible row's index in `all`.
    positions: Vec<usize>,
    /// Files (or, in the combined list, paths) before and after the filter.
    pub total: usize,
    pub shown: usize,
    pub folders: Vec<Folder>,
    members: Vec<usize>,
    all: Vec<Row>,
}
impl PaneModel {
    fn new(pane: Pane) -> Self {
        Self {
            pane,
            rows: vec![],
            positions: vec![],
            total: 0,
            shown: 0,
            folders: vec![],
            members: vec![],
            all: vec![],
        }
    }
    /// Recomputes the visible rows; `collapsed(section, path)` names closed folders.
    pub fn flatten(&mut self, collapsed: &dyn Fn(u8, &str) -> bool) {
        self.rows.clear();
        self.positions.clear();
        let mut index = 0;
        while let Some(&row) = self.all.get(index) {
            self.positions.push(index);
            if let Row::Folder { folder, depth, .. } = row {
                let folder_row = &self.folders[folder];
                let expanded = !collapsed(folder_row.section, &folder_row.path);
                self.rows.push(Row::Folder { folder, depth, expanded });
                index = if expanded { index + 1 } else { folder_row.end };
            } else {
                self.rows.push(row);
                index += 1;
            }
        }
    }
    pub fn members(&self, folder: usize) -> &[usize] {
        &self.members[self.folders[folder].members.clone()]
    }
    /// The snapshot entries a row stands for: a file and its staged partner, or every
    /// file under a folder, collapsed or not.
    pub fn entries(&self, row: Row) -> impl Iterator<Item = usize> + '_ {
        let (pair, members) = match row {
            Row::File { entry, partner, .. } => ([Some(entry), partner], &[][..]),
            Row::Folder { folder, .. } => ([None, None], self.members(folder)),
            Row::Heading(..) => ([None, None], &[][..]),
        };
        pair.into_iter().flatten().chain(members.iter().copied())
    }
    /// Every file this pane shows, including those inside collapsed folders.
    pub fn files(&self) -> impl Iterator<Item = usize> + '_ {
        self.all.iter().flat_map(|row| match *row {
            Row::File { entry, partner, .. } => [Some(entry), partner],
            _ => [None, None],
        }).flatten()
    }
    /// The visible row that shows `entry`, or the collapsed folder that hides it.
    pub fn position(&self, entry: usize) -> Option<usize> {
        let target = self.all.iter().position(|row| {
            matches!(*row, Row::File { entry: file, partner, .. } if file == entry || partner == Some(entry))
        })?;
        self.positions.partition_point(|&position| position <= target).checked_sub(1)
    }
    /// The folder row above `index` that contains it.
    pub fn parent(&self, index: usize) -> Option<usize> {
        let depth = self.rows.get(index)?.depth();
        (0..index).rev().find(|&row| {
            matches!(self.rows[row], Row::Folder { depth: folder, .. } if folder < depth)
        }).filter(|_| depth > 0)
    }
}

/// The text a tree row shows for a file: its last path component.
pub(crate) fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed.rfind('/').map_or(path, |slash| &path[slash + 1..])
}

#[derive(Clone, Copy)]
struct Item {
    entry: usize,
    partner: Option<usize>,
}

fn group(entries: &[Change], group: Group) -> Range<usize> {
    let start = entries.partition_point(|entry| entry.group < group);
    start..start + entries[start..].partition_point(|entry| entry.group == group)
}

fn singles(range: Range<usize>) -> Vec<Item> {
    range.map(|entry| Item { entry, partner: None }).collect()
}

/// Unstaged and untracked files share one list, both already sorted by path.
fn unstaged(entries: &[Change]) -> Vec<Item> {
    let mut items = singles(group(entries, Group::Unstaged));
    items.extend(singles(group(entries, Group::Untracked)));
    items.sort_by(|a, b| entries[a.entry].path.cmp(&entries[b.entry].path));
    items
}

/// One item per path: its working-tree side first, paired with its staged side.
fn combined(entries: &[Change]) -> Vec<Item> {
    let mut indices = [Group::Staged, Group::Unstaged, Group::Untracked]
        .into_iter()
        .flat_map(|g| group(entries, g))
        .collect::<Vec<_>>();
    indices.sort_by(|&a, &b| {
        entries[a].path.cmp(&entries[b].path).then(entries[b].group.cmp(&entries[a].group))
    });
    let mut items = Vec::with_capacity(indices.len());
    let mut index = 0;
    while let Some(&entry) = indices.get(index) {
        let partner = indices.get(index + 1).copied().filter(|&next| entries[next].path == entries[entry].path);
        items.push(Item { entry, partner });
        index += 1 + usize::from(partner.is_some());
    }
    items
}

/// Builds each pane of `mode`. `shown(entry)` is the filter; the combined list shows a
/// path when its working-tree side matches, which has the same path as its partner.
pub(crate) fn build(entries: &[Change], mode: ViewMode, shown: &dyn Fn(usize) -> bool) -> Vec<PaneModel> {
    mode.panes().iter().map(|&pane| {
        let mut model = PaneModel::new(pane);
        let sections = match pane {
            Pane::Unstaged => vec![(Some(Group::Conflicted), singles(group(entries, Group::Conflicted))), (None, unstaged(entries))],
            Pane::Staged => vec![(None, singles(group(entries, Group::Staged)))],
            Pane::Combined => vec![(Some(Group::Conflicted), singles(group(entries, Group::Conflicted))), (None, combined(entries))],
        };
        for (section, (heading, items)) in sections.into_iter().enumerate() {
            model.total += items.len();
            let items = items.into_iter().filter(|item| shown(item.entry)).collect::<Vec<_>>();
            model.shown += items.len();
            if items.is_empty() {
                continue;
            }
            if let Some(group) = heading {
                model.all.push(Row::Heading(group, items.len()));
            }
            if mode == ViewMode::Tree {
                tree(entries, &items, section as u8, &mut model);
            } else {
                model.all.extend(items.iter().map(|item| Row::File { entry: item.entry, partner: item.partner, depth: 0 }));
            }
        }
        model.flatten(&|_, _| false);
        model
    }).collect()
}

#[derive(Default)]
struct Node {
    name: String,
    folders: Vec<Node>,
    files: Vec<usize>,
}

fn tree(entries: &[Change], items: &[Item], section: u8, model: &mut PaneModel) {
    let mut root = Node::default();
    // In path order every folder's files are contiguous, so a new component is always
    // the newest child: no lookup per path.
    for item in items {
        let path = entries[item.entry].path.trim_end_matches('/');
        let mut node = &mut root;
        if let Some((folders, _)) = path.rsplit_once('/') {
            for name in folders.split('/') {
                if node.folders.last().is_none_or(|folder| folder.name != name) {
                    node.folders.push(Node { name: name.to_owned(), ..Node::default() });
                }
                node = node.folders.last_mut().unwrap();
            }
        }
        node.files.push(item.entry);
    }
    sort(&mut root, entries);
    flatten(&root, "", 0, section, model);
}

/// Folders first, then files, each by name ignoring case.
fn sort(node: &mut Node, entries: &[Change]) {
    node.folders.sort_by_cached_key(|folder| (folder.name.to_lowercase(), folder.name.clone()));
    node.files.sort_by_cached_key(|&file| {
        let name = file_name(&entries[file].path);
        (name.to_lowercase(), name.to_owned())
    });
    for folder in &mut node.folders {
        sort(folder, entries);
    }
}

fn flatten(node: &Node, parent: &str, depth: u16, section: u8, model: &mut PaneModel) {
    for folder in &node.folders {
        let (mut label, mut inner) = (folder.name.clone(), folder);
        while inner.files.is_empty() && inner.folders.len() == 1 {
            inner = &inner.folders[0];
            label.push('/');
            label.push_str(&inner.name);
        }
        let path = if parent.is_empty() { label.clone() } else { format!("{parent}/{label}") };
        let index = model.folders.len();
        let first = model.members.len();
        model.all.push(Row::Folder { folder: index, depth, expanded: true });
        model.folders.push(Folder { path, label, section, members: first..first, end: 0 });
        let path = model.folders[index].path.clone();
        flatten(inner, &path, depth.saturating_add(1), section, model);
        model.folders[index].members = first..model.members.len();
        model.folders[index].end = model.all.len();
    }
    for &file in &node.files {
        model.members.push(file);
        model.all.push(Row::File { entry: file, partner: None, depth });
    }
}

#[cfg(test)]
#[path = "commit_file_tree_tests.rs"]
mod tests;
