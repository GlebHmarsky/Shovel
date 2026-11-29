use super::*;
use crate::workspace_style::Palette;

/// The two panes borrow rows from the same reviewed snapshot. Conflicts keep their own
/// heading; unstaged and untracked files share one list sorted by path, told apart by badge.
pub(super) struct FileList<'a> {
    groups: [Vec<&'a Change>; 2],
}
pub(super) enum Row<'a> {
    Heading(Group, usize),
    File(&'a Change),
}
impl<'a> FileList<'a> {
    pub fn new(context: Option<&'a Context>, staged: bool) -> Self {
        Self::from_entries(context.map_or(&[], |context| &context.entries), staged)
    }

    pub fn from_entries(entries: &'a [Change], staged: bool) -> Self {
        let rows = |group| {
            let start = entries.partition_point(|entry| entry.group < group);
            let remaining = &entries[start..];
            &remaining[..remaining.partition_point(|entry| entry.group == group)]
        };
        let groups = if staged {
            [rows(Group::Staged).iter().collect(), vec![]]
        } else {
            // Both groups arrive sorted by path; merge them in that order.
            let (mut unstaged, mut untracked) = (rows(Group::Unstaged).iter().peekable(), rows(Group::Untracked).iter().peekable());
            let mut merged = Vec::with_capacity(unstaged.len() + untracked.len());
            loop {
                let next = match (unstaged.peek(), untracked.peek()) {
                    (Some(a), Some(b)) if b.path < a.path => untracked.next(),
                    (Some(_), _) => unstaged.next(),
                    (None, _) => untracked.next(),
                };
                let Some(entry) = next else { break };
                merged.push(entry);
            }
            [rows(Group::Conflicted).iter().collect(), merged]
        };
        Self { groups }
    }
    pub fn count(&self) -> usize {
        self.groups.iter().map(Vec::len).sum()
    }
    pub fn row_count(&self) -> usize {
        self.count()
            + self.groups.iter().filter(|group| {
                group.first().is_some_and(|entry| has_heading(entry.group))
            }).count()
    }
    pub fn row(&self, mut index: usize) -> Option<Row<'a>> {
        for group in &self.groups {
            let Some(first) = group.first() else { continue };
            if has_heading(first.group) {
                if index == 0 {
                    return Some(Row::Heading(first.group, group.len()));
                }
                index -= 1;
            }
            if let Some(entry) = group.get(index) {
                return Some(Row::File(entry));
            }
            index -= group.len();
        }
        None
    }
    pub fn entries(&self) -> impl Iterator<Item = &'a Change> + '_ {
        self.groups.iter().flatten().copied()
    }
    pub fn inclusive_range(
        &self,
        anchor: &(Group, String),
        end: &(Group, String),
    ) -> Option<impl Iterator<Item = &'a Change>> {
        let index = |(group, path): &(Group, String)| {
            self.entries().position(|file| file.group == *group && file.path == *path)
        };
        let first = index(anchor)?;
        let last = index(end)?;
        Some(self.entries().skip(first.min(last)).take(first.abs_diff(last) + 1))
    }
    pub fn stageable(&self, staged: bool) -> impl Iterator<Item = &'a Change> {
        self.entries().filter(move |entry| staged || entry.group.can_stage())
    }
}
fn has_heading(group: Group) -> bool {
    group == Group::Conflicted
}
fn group_name(group: Group) -> String {
    text(match group {
        Group::Conflicted => "ChangesConflicted",
        Group::Staged => "ChangesStaged",
        Group::Unstaged => "ChangesUnstaged",
        Group::Untracked => "ChangesUntracked",
        Group::Ignored => "ChangesIgnored",
    })
}
pub(super) fn heading(ui: &mut egui::Ui, group: Group, count: usize) {
    let name = group_name(group);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), egui::Sense::hover());
    let palette = Palette::current(ui);
    ui.painter().rect_filled(rect, 0., palette.raised);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(1., palette.border),
    );
    ui.put(
        rect.shrink2(egui::vec2(6., 0.)),
        egui::Label::new(
            egui::RichText::new(strings::format(
                "CommitFileGroup",
                &[&name, &count.to_string()],
            ))
            .small()
            .strong(),
        )
        .halign(egui::Align::Min),
    );
}
pub(super) fn file_row(ui: &mut egui::Ui, entry: &Change, selected: bool) -> egui::Response {
    let p = Palette::current(ui);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), egui::Sense::click());
    let window_focused = ui.input(|input| input.focused);
    let highlighted = selected || response.hovered();
    if highlighted {
        let fill = if selected && window_focused {
            p.active_selection
        } else if selected && !p.high_contrast && !ui.visuals().dark_mode {
            egui::Color32::from_gray(96)
        } else if selected {
            p.selected
        } else {
            p.hover
        };
        ui.painter().rect_filled(rect, 2., fill);
    }
    if window_focused && response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            2.,
            egui::Stroke::new(1., p.focus),
            egui::StrokeKind::Inside,
        );
    }
    let fg = if highlighted {
        p.selection_text
    } else {
        p.text
    };
    let code = match entry.group {
        Group::Conflicted => 'M',
        Group::Untracked => 'A',
        _ => entry.code,
    };
    crate::workspace_style::status_badge(
        ui,
        egui::pos2(rect.left() + 13., rect.center().y),
        code,
        entry.group == Group::Conflicted,
        ui.visuals().dark_mode || highlighted,
    );
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let path = crate::path_text::PathText::new(ui.ctx(), &entry.path);
    let original = entry
        .original
        .as_ref()
        .map(|p| crate::path_text::PathText::new(ui.ctx(), p));
    let mut job = egui::text::LayoutJob::simple_singleline(
        path.visual().to_owned(),
        egui::FontId::proportional(13.),
        fg,
    );
    job.wrap.max_width = (rect.width() - 31.).max(1.);
    job.wrap.max_rows = 1;
    let galley = painter.layout_job(job);
    painter.galley(
        egui::pos2(rect.left() + 25., rect.center().y - galley.size().y / 2.),
        galley,
        fg,
    );
    let kind = text(&format!("ChangeCode{}", entry.code));
    let group = group_name(entry.group);
    let label = |path: &str, original: Option<&str>| {
        let status = if entry.group == Group::Untracked {
            strings::format("CommitUntrackedRow", &[&group, path])
        } else {
            strings::format("CommitChangeRow", &[&group, &kind, path])
        };
        match original {
            Some(old) => strings::format("CommitOriginalPath", &[&status, old]),
            None => status,
        }
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            ui.is_enabled(),
            selected,
            label(path.spoken(), original.as_ref().map(|p| p.spoken())),
        )
    });
    response.on_hover_ui(|ui| {
        ui.label(label(path.visual(), original.as_ref().map(|p| p.visual())));
    })
}
impl Editor {
    /// The Unstaged and Staged panes with their Stage and Unstage buttons.
    pub(super) fn show_file_lists(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // A scroll area's content can extend its panel's frame beyond the reserved space.
        // Clip both the egui splitter's paint and its input to the area above the editor.
        let clip = ui.clip_rect();
        ui.shrink_clip_rect(ui.available_rect_before_wrap());
        // The status-error panel above only appears on failure and would shift the
        // automatic IDs below it; a fixed scope keeps file rows focused across it.
        let rows_scope = egui::Id::unique(("commit-file-rows", self.inline, &self.path));
        let files = egui::Panel::left(if self.inline {
            "inline_commit_files"
        } else {
            "commit_files"
        })
        .default_size(self.files_width)
        .max_size((ui.available_width() - 200.).max(220.))
        .min_size(220.)
        .resizable(true)
        .show(ui, |ui| ui.scope_builder(egui::UiBuilder::new().scope_id(rows_scope), |ui| {
            let mut chosen = None;
            let snapshot = self.context.clone();
            let preview = self.preview_rows.clone();
            let entries = snapshot
                .as_ref()
                .map(|context| context.entries.as_slice())
                .or(preview.as_deref());
            let mid = ui.max_rect().center().y;
            let palette = crate::workspace_style::Palette::current(ui);
            for staged in [false, true] {
                let rows = FileList::from_entries(entries.unwrap_or_default(), staged);
                let count = rows.count();
                let header = egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.strong(strings::format(
                                if staged {
                                    "CommitStagedCount"
                                } else {
                                    "CommitUnstagedCount"
                                },
                                &[&count.to_string()],
                            ));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let selected = self.selection.iter().any(|(group, _)| {
                                        if staged {
                                            *group == Group::Staged
                                        } else {
                                            group.can_stage()
                                        }
                                    });
                                    let all = ui.input(|i| i.modifiers.shift);
                                    let key = match (staged, all) {
                                        (false, false) => "CommitStage",
                                        (false, true) => "CommitStageAll",
                                        (true, false) => "CommitUnstage",
                                        (true, true) => "CommitUnstageAll",
                                    };
                                    if ui
                                        .add_enabled(
                                            self.working_ready()
                                                && if all {
                                                    rows.stageable(staged).next().is_some()
                                                } else {
                                                    selected
                                                },
                                            egui::Button::new(text(key))
                                                .min_size(egui::vec2(88., 22.)),
                                        )
                                        .on_hover_text(text(if staged {
                                            "CommitUnstageShift"
                                        } else {
                                            "CommitStageShift"
                                        }))
                                        .clicked()
                                    {
                                        self.stage(staged, all, &ctx);
                                    }
                                },
                            );
                        });
                    });
                ui.painter().hline(
                    header.response.rect.x_range(),
                    header.response.rect.bottom(),
                    egui::Stroke::new(1., palette.border),
                );
                let height = if staged {
                    ui.available_height()
                } else {
                    mid - ui.next_widget_position().y
                }
                .max(32.);
                let empty_snapshot = count == 0 && entries.is_some();
                egui::ScrollArea::vertical()
                    .id_salt(("files", staged))
                    .auto_shrink([false, false])
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show_rows(
                        ui,
                        22.,
                        rows.row_count() + usize::from(empty_snapshot),
                        |ui, range| {
                            if empty_snapshot {
                                ui.weak(text(if staged {
                                    "CommitNoStaged"
                                } else {
                                    "CommitNoUnstaged"
                                }));
                                return;
                            }
                            for index in range {
                                let entry = match rows.row(index) {
                                    Some(Row::Heading(group, count)) => {
                                        heading(ui, group, count);
                                        continue;
                                    }
                                    Some(Row::File(entry)) => entry,
                                    None => continue,
                                };
                                let key = (entry.group, entry.path.clone());
                                let selected = self.selection.contains(&key);
                                let response = ui
                                    .push_id((entry.group as u8, &entry.path), |ui| {
                                        if self.working_blocked() {
                                            ui.disable();
                                        }
                                        file_row(ui, entry, selected)
                                    })
                                    .inner;
                                let modifiers = ui.input(|input| input.modifiers);
                                if response.clicked() {
                                    response.request_focus();
                                    self.files_focus = Some(response.id);
                                    let range = self.selection_anchor.as_ref()
                                        .filter(|_| modifiers.shift)
                                        .and_then(|anchor| rows.inclusive_range(anchor, &key));
                                    let move_anchor = range.is_none();
                                    let mut selection = if modifiers.ctrl {
                                        self.selection.clone()
                                    } else {
                                        BTreeSet::new()
                                    };
                                    if let Some(range) = range {
                                        selection.extend(range.map(|file| (file.group, file.path.clone())));
                                    } else if selected && modifiers.ctrl && !modifiers.shift {
                                        selection.remove(&key);
                                    } else {
                                        selection.insert(key.clone());
                                    }
                                    chosen = Some(Leave::Select {
                                        entry: Box::new(entry.clone()),
                                        selection,
                                        move_anchor,
                                        stage: false,
                                    });
                                }
                                if response.double_clicked() && modifiers.is_none() {
                                    chosen = Some(Leave::Select {
                                        entry: Box::new(entry.clone()),
                                        selection: BTreeSet::from([key]),
                                        move_anchor: true,
                                        stage: staged || entry.group.can_stage(),
                                    });
                                }
                                if response.secondary_clicked() && !self.action_busy() {
                                    response.request_focus();
                                    self.files_focus = Some(response.id);
                                    if let Some(context) = self.context.clone() {
                                        let entries = if selected {
                                            self.selected_entries(&context, staged)
                                        } else {
                                            vec![entry.clone()]
                                        };
                                        chosen = Some(Leave::Menu(Box::new(file_menu::Menu {
                                            selected: file_menu::Selection { context, entries },
                                            entry: entry.clone(),
                                            position: response
                                                .interact_pointer_pos()
                                                .unwrap_or(response.rect.left_bottom()),
                                            layer: ui.layer_id(),
                                        })));
                                    }
                                }
                            }
                        },
                    );
                if !staged {
                    ui.separator();
                }
            }
            if let Some(next) = chosen {
                self.request_leave(next, &ctx);
            }
        }));
        ui.set_clip_rect(clip);
        self.files_width = files.response.rect.width();
    }
}
