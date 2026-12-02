//! The editable single-line field model, backed by `GUIMaker`'s text editor.
//!
//! Motioner used to keep its own character-index editor in `text_edit.rs`
//! (305 lines). D-0064 makes `GUIMaker`'s `input::text_editor::TextEditor` the
//! one editor for the whole library, so this module is a thin view adapter:
//! it keeps the **character-index** caret and selection the painter reads and
//! the small key surface the editor's call sites use, and delegates every edit
//! to `GUIMaker`. There is no second editing engine.
//!
//! `GUIMaker` edits by grapheme and moves by grapheme, so a combining mark or an
//! emoji is deleted as one unit; the old editor deleted single code points.

use guimaker::components::TextFieldModel;
use guimaker::input::text_editor::{
    EditorKey, Modifiers as EditorModifiers, NullClipboard, TextEditor,
};
use guimaker::view::Element;

/// The key an editor field consumes, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Ctrl+A.
    SelectAll,
    /// Enter (commit).
    Commit,
    /// Escape (cancel).
    Cancel,
    /// Tab (next field).
    Next,
    /// Shift+Tab (previous field).
    Previous,
}

/// One line being edited.
#[derive(Debug, Clone)]
pub struct TextEdit {
    /// `GUIMaker`'s field model: its editor owns the text, caret, selection
    /// and history, and its view draws the field on a `GUIMaker` screen.
    model: TextFieldModel,
}

impl TextEdit {
    /// Starts editing `text` with the caret at the end and nothing selected.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            model: TextFieldModel::new(TextEditor::new(text).with_single_line(true)),
        }
    }

    /// Starts editing `text` with everything selected (clicking a field).
    #[must_use]
    pub fn select_all(text: impl Into<String>) -> Self {
        let mut editor = TextEditor::new(text).with_single_line(true);
        editor.select_all();
        Self {
            model: TextFieldModel::new(editor),
        }
    }

    /// Shows `placeholder` while the field is empty.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: &str) -> Self {
        placeholder.clone_into(&mut self.model.placeholder);
        self
    }

    /// The text as a `GUIMaker` run with the real caret and selection, for a
    /// host that draws its own field surface around it.
    pub(crate) fn editing_text<Msg: Clone>(
        &self,
        role: guimaker::prelude::TypeRole,
    ) -> Element<Msg> {
        let editor = &self.model.editor;
        let mut run = guimaker::prelude::text::<Msg>(editor.text())
            .text_role(role)
            .lines(1)
            .caret(editor.caret());
        if let Some((start, end)) = editor.selection() {
            run = run.selection(start, end);
        }
        run
    }
    /// The current text.
    #[must_use]
    pub fn text(&self) -> &str {
        self.model.editor.text()
    }

    /// The caret position in characters.
    #[must_use]
    pub fn caret(&self) -> usize {
        self.byte_to_char(self.model.editor.caret())
    }

    /// The selection as `(start, end)` character indices, `start <= end`.
    #[must_use]
    pub fn selection(&self) -> (usize, usize) {
        self.model.editor.selection().map_or_else(
            || {
                let caret = self.caret();
                (caret, caret)
            },
            |(start, end)| (self.byte_to_char(start), self.byte_to_char(end)),
        )
    }

    /// Whether anything is selected.
    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.model.editor.selection().is_some()
    }

    /// Replaces the whole text and puts the caret at the end.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.model.editor.set_text(text);
    }

    /// Selects everything.
    pub fn select_all_in_place(&mut self) {
        self.model.editor.select_all();
    }

    /// Replaces the selection (or inserts at the caret) with `insert`.
    pub fn insert(&mut self, insert: &str) {
        if insert.is_empty() {
            if self.has_selection() {
                self.press(EditorKey::Backspace, false);
            }
            return;
        }
        for ch in insert.chars() {
            self.press(EditorKey::Char(ch), false);
        }
    }

    /// Inserts one character.
    pub fn insert_char(&mut self, c: char) {
        self.press(EditorKey::Char(c), false);
    }

    /// Deletes the selection, or the grapheme before the caret.
    pub fn backspace(&mut self) {
        self.press(EditorKey::Backspace, false);
    }

    /// Deletes the selection, or the grapheme after the caret.
    pub fn delete(&mut self) {
        self.press(EditorKey::Delete, false);
    }

    /// Moves the caret left, extending the selection when `extend`.
    pub fn left(&mut self, extend: bool) {
        self.press(EditorKey::Left, extend);
    }

    /// Moves the caret right, extending the selection when `extend`.
    pub fn right(&mut self, extend: bool) {
        self.press(EditorKey::Right, extend);
    }

    /// Moves the caret to the start, extending the selection when `extend`.
    pub fn home(&mut self, extend: bool) {
        self.press(EditorKey::Home, extend);
    }

    /// Moves the caret to the end, extending the selection when `extend`.
    pub fn end(&mut self, extend: bool) {
        self.press(EditorKey::End, extend);
    }

    /// Applies a non-character key. Returns `true` when the field still has
    /// focus (false for commit and cancel, which the caller handles).
    pub fn key(&mut self, key: EditKey, shift: bool) -> bool {
        match key {
            EditKey::Backspace => self.press(EditorKey::Backspace, shift),
            EditKey::Delete => self.press(EditorKey::Delete, shift),
            EditKey::Left => self.press(EditorKey::Left, shift),
            EditKey::Right => self.press(EditorKey::Right, shift),
            EditKey::Home => self.press(EditorKey::Home, shift),
            EditKey::End => self.press(EditorKey::End, shift),
            EditKey::SelectAll => {
                self.model.editor.select_all();
            }
            EditKey::Commit | EditKey::Cancel | EditKey::Next | EditKey::Previous => return false,
        }
        true
    }

    /// The field as a `GUIMaker` element: `GUIMaker`'s text-field surface with
    /// the real caret and selection while `focused`, emitting `message` when
    /// clicked.
    pub(crate) fn view<Msg: Clone>(&self, focused: bool, message: Msg) -> Element<Msg> {
        self.model.view_with_focus(focused, |_| message.clone())
    }

    /// Feeds one key to the `GUIMaker` editor.
    fn press(&mut self, key: EditorKey, extend: bool) {
        let mut clipboard = NullClipboard;
        let modifiers = if extend {
            EditorModifiers::shift()
        } else {
            EditorModifiers::none()
        };
        self.model
            .editor
            .handle_key(key, modifiers, 0.0, &mut clipboard);
    }

    /// Character index of a byte offset on a grapheme boundary.
    fn byte_to_char(&self, byte: usize) -> usize {
        self.model.editor.text()[..byte].chars().count()
    }
}

impl PartialEq for TextEdit {
    /// Two fields are equal when the text, caret and selection are equal;
    /// `GUIMaker`'s editor also holds caches and history that are not identity.
    fn eq(&self, other: &Self) -> bool {
        self.text() == other.text()
            && self.caret() == other.caret()
            && self.selection() == other.selection()
    }
}

impl Eq for TextEdit {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_the_selection_and_moves_the_caret() {
        let mut edit = TextEdit::select_all("960");
        edit.insert_char('4');
        assert_eq!(edit.text(), "4");
        assert_eq!(edit.caret(), 1);
        assert!(!edit.has_selection());
        edit.insert_char('2');
        assert_eq!(edit.text(), "42");
        edit.home(false);
        edit.insert_char('1');
        assert_eq!(edit.text(), "142");
        assert_eq!(edit.caret(), 1);
    }

    #[test]
    fn backspace_and_delete_respect_the_selection() {
        let mut edit = TextEdit::new("abcd");
        edit.backspace();
        assert_eq!(edit.text(), "abc");
        edit.home(false);
        edit.delete();
        assert_eq!(edit.text(), "bc");
        edit.select_all_in_place();
        edit.backspace();
        assert_eq!(edit.text(), "");
        assert_eq!(edit.caret(), 0);
        edit.backspace();
        edit.delete();
        assert_eq!(edit.text(), "");
    }

    #[test]
    fn arrows_extend_the_selection_only_with_shift() {
        let mut edit = TextEdit::new("abcd");
        edit.left(false);
        edit.left(false);
        assert_eq!(edit.caret(), 2);
        assert!(!edit.has_selection());
        edit.left(true);
        assert_eq!(edit.selection(), (1, 2));
        edit.right(true);
        edit.right(true);
        assert_eq!(edit.selection(), (2, 3));
        edit.insert("X");
        assert_eq!(edit.text(), "abXd");
    }

    #[test]
    fn home_end_and_select_all() {
        let mut edit = TextEdit::new("hello");
        edit.home(false);
        assert_eq!(edit.caret(), 0);
        edit.end(true);
        assert_eq!(edit.selection(), (0, 5));
        edit.key(EditKey::SelectAll, false);
        assert_eq!(edit.selection(), (0, 5));
    }

    #[test]
    fn multi_byte_text_is_edited_by_character() {
        let mut edit = TextEdit::new("ñandú");
        edit.left(false);
        edit.backspace();
        assert_eq!(edit.text(), "ñanú");
        edit.home(false);
        edit.right(false);
        edit.insert("ó");
        assert_eq!(edit.text(), "ñóanú");
    }

    #[test]
    fn commit_and_cancel_leave_the_field() {
        let mut edit = TextEdit::new("1");
        assert!(!edit.key(EditKey::Commit, false));
        assert!(!edit.key(EditKey::Cancel, false));
        assert!(edit.key(EditKey::Left, false));
        assert!(!edit.key(EditKey::Next, false));
        assert!(!edit.key(EditKey::Previous, false));
    }

    #[test]
    fn a_combining_mark_is_deleted_as_one_grapheme() {
        // "a" plus a combining acute is one grapheme in two code points. The
        // old editor deleted one code point and left a bare "a"; `GUIMaker`
        // deletes the grapheme.
        let mut edit = TextEdit::new("a\u{0301}");
        edit.backspace();
        assert_eq!(edit.text(), "");
        assert_eq!(edit.caret(), 0);
    }
}
