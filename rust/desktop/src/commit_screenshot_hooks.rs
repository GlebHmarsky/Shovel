//! Entry points the screenshot scenes use to reach Local Changes dialogs without
//! clicking through the file list, whose layout changes more often than its menus.
use super::*;

/// The file menu's Ignore… on the untracked `path`, as choosing it there does.
pub(crate) fn begin_ignore(editor: &mut Editor, path: &str, ctx: &egui::Context) -> bool {
    let Some(context) = editor.context.clone() else {
        return false;
    };
    let Some(entry) = context.change(Group::Untracked, path).cloned() else {
        return false;
    };
    let selection = file_menu::Selection { context, entries: vec![entry] };
    editor.begin_ignore(selection, shovel_core::file_rules::Action::IgnorePaths, ctx);
    true
}

/// The Ignore dialog has read its rule files and chosen one.
pub(crate) fn ignore_ready(editor: &Editor) -> bool {
    editor
        .file_confirmation
        .as_ref()
        .and_then(|confirmation| confirmation.ignore.as_ref())
        .is_some_and(|form| form.chosen().is_some())
}

/// Puts text in the subject and description fields, as a restored draft does.
pub(crate) fn set_message(editor: &mut Editor, subject: &str, description: &str) {
    editor.draft.subject = subject.to_owned();
    editor.draft.description = description.to_owned();
}

/// Types `text` into the file filter box.
pub(crate) fn set_filter(editor: &mut Editor, text: &str) {
    editor.file_view.filter = text.to_owned();
}
