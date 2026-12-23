//! Selecting and copying text with the mouse.

use crate::data::MailData;
use crate::event::{Cmd, ToastLevel};
use crate::hit::TextArea;
use crate::keymap::{Key, KeyName};
use crate::selection::{Press, Selection};
use crate::state::AppState;
use crate::view::selected_text;

impl AppState {
    /// Forgets the selection and a button that is held down.
    pub(super) fn drop_selection(&mut self) {
        self.selection = None;
        self.press = None;
    }

    /// Any key ends the selection. Ctrl+C copies it first, and Esc does
    /// nothing else. True when the key is used up.
    pub(super) fn selection_key(
        &mut self,
        data: &dyn MailData,
        key: Key,
        cmds: &mut Vec<Cmd>,
    ) -> bool {
        self.press = None;
        let Some(selection) = self.selection.take() else {
            return false;
        };
        match key.name {
            KeyName::Char('c') if key.ctrl && !key.alt => {
                self.copy_selection(data, &selection, cmds);
                true
            }
            KeyName::Esc => true,
            _ => false,
        }
    }

    fn copy_selection(&mut self, data: &dyn MailData, s: &Selection, cmds: &mut Vec<Cmd>) {
        let text = selected_text(self, data, s);
        if !text.trim().is_empty() {
            cmds.push(Cmd::CopyToClipboard(text));
            self.notify("Copied", ToastLevel::Success, false, cmds);
        }
    }

    /// The pointer moved with the button down: starts or extends the
    /// selection.
    pub(super) fn drag_text(&mut self, x: u16, y: u16) {
        let scroll = self.reader.scroll;
        if let Some(Press { x: px, y: py, .. }) = self.press.take_if(|p| p.is_drag(x, y)) {
            // Text outside every area, such as the status line and pane
            // titles, is selected by the row.
            let area = self.hits.text_area(px, py).unwrap_or(TextArea {
                rect: ratatui::layout::Rect::new(0, py, self.size.0, 1),
                reader: false,
            });
            self.last_click = None;
            self.selection = Some(Selection::new(
                area,
                (px, py),
                self.screen,
                &self.reader.doc,
                scroll,
            ));
        }
        let Some(s) = self.selection.as_mut().filter(|s| s.dragging) else {
            return;
        };
        s.extend((x, y), scroll);
        if s.pull() == 0 {
            s.scroll_at = None;
        } else if s.scroll_at.is_none() {
            self.pull_now();
        }
    }

    /// The button was let go.
    pub(super) fn release_text(&mut self, data: &dyn MailData, cmds: &mut Vec<Cmd>) {
        let Some(s) = self.selection.as_mut().filter(|s| s.dragging) else {
            return;
        };
        s.dragging = false;
        s.scroll_at = None;
        if self.config.copy_on_select {
            let s = s.clone();
            self.copy_selection(data, &s, cmds);
        }
    }

    /// Scrolls the reader when a drag is held past its edge and the next
    /// step is due.
    pub(super) fn pull_selection(&mut self) {
        let now = self.clock.now();
        if self
            .selection
            .as_ref()
            .and_then(|s| s.scroll_at)
            .is_some_and(|at| at <= now)
        {
            self.pull_now();
        }
    }

    fn pull_now(&mut self) {
        let Some(delta) = self.selection.as_ref().map(Selection::pull) else {
            return;
        };
        let before = self.reader.scroll;
        let layout = self.layout();
        self.scroll_reader(&layout, delta);
        let (scroll, now) = (self.reader.scroll, self.clock.now());
        if let Some(s) = self.selection.as_mut() {
            s.scrolled(scroll);
            // At the end of the text there is nothing to wait for.
            s.scroll_at = None;
            if scroll != before {
                s.schedule_scroll(now);
            }
        }
    }

    /// Drops a selection whose text is gone: the screen changed, or the
    /// reader shows other lines.
    pub(super) fn check_selection(&mut self) {
        let doc = &self.reader.doc;
        let screen = self.screen;
        self.selection
            .take_if(|s| !s.is_on(screen) || !s.follow(doc));
    }
}
