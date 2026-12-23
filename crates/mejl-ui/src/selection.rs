//! Selecting text with the mouse.
//!
//! mejl captures the mouse, so the terminal never sees a drag and cannot
//! select anything itself. A drag inside mejl selects cells instead, kept
//! to the text area it started in (see [`crate::hit::TextArea`]).
//!
//! Most areas are plain screen cells. The reader is different: its
//! selection holds document lines, so it moves with the text when the
//! reader scrolls and can be longer than the screen.
//!
//! Nothing is recorded while drawing. The text is read back by painting
//! the current state again when it is copied, see
//! [`crate::view::selected_text`].

use std::sync::Arc;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use mejl_render::Join;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::hit::{HitTarget, TextArea};
use crate::reader::ReaderDoc;
use crate::state::Screen;
use crate::text::width;

/// Time between scroll steps while a drag is held past the reader's edge.
const SCROLL_EVERY: Duration = Duration::from_millis(50);

/// The left button went down here and has not moved far enough to select.
#[derive(Clone, Debug)]
pub(crate) struct Press {
    pub(crate) x: u16,
    pub(crate) y: u16,
    pub(crate) target: Option<HitTarget>,
}

impl Press {
    /// Is a pointer at `x`, `y` a drag? One cell of slip on something
    /// clickable is still a click.
    pub(crate) fn is_drag(&self, x: u16, y: u16) -> bool {
        let slip = match self.target {
            None | Some(HitTarget::Pane(_) | HitTarget::Popup | HitTarget::Backdrop) => 0,
            Some(_) => 1,
        };
        self.x.abs_diff(x).max(self.y.abs_diff(y)) > slip
    }
}

/// A cell of the area: row, then column. Rows count document lines in the
/// reader and screen rows elsewhere.
type Point = (usize, u16);

#[derive(Clone, Debug)]
pub(crate) enum Source {
    /// Cells of the screen it was made on.
    Screen(Screen),
    /// Lines of this reader document.
    Reader(Arc<ReaderDoc>),
}

/// Selected text. Both ends are part of it.
#[derive(Clone, Debug)]
pub(crate) struct Selection {
    pub(crate) area: Rect,
    pub(crate) source: Source,
    anchor: Point,
    head: Point,
    /// The button is still down.
    pub(crate) dragging: bool,
    /// Where the pointer is.
    pointer: (u16, u16),
    /// When to scroll next, while the pointer is past the reader's edge.
    pub(crate) scroll_at: Option<Timestamp>,
}

impl Selection {
    /// Starts a selection at `at`. `scroll` is the reader's first line.
    pub(crate) fn new(
        area: TextArea,
        at: (u16, u16),
        screen: Screen,
        doc: &Arc<ReaderDoc>,
        scroll: usize,
    ) -> Selection {
        let mut s = Selection {
            area: area.rect,
            source: if area.reader {
                Source::Reader(Arc::clone(doc))
            } else {
                Source::Screen(screen)
            },
            anchor: (0, 0),
            head: (0, 0),
            dragging: true,
            pointer: at,
            scroll_at: None,
        };
        s.anchor = s.point(at, scroll);
        s.head = s.anchor;
        s
    }

    pub(crate) fn in_reader(&self) -> bool {
        matches!(self.source, Source::Reader(_))
    }

    /// Is `screen` still the one it was made on? Only the mail screen has
    /// a reader.
    pub(crate) fn is_on(&self, screen: Screen) -> bool {
        match self.source {
            Source::Screen(s) => s == screen,
            Source::Reader(_) => screen == Screen::Mail,
        }
    }

    fn point(&self, (x, y): (u16, u16), scroll: usize) -> Point {
        let a = self.area;
        let last_col = a.width.saturating_sub(1);
        let top = if self.in_reader() { scroll } else { 0 };
        if y < a.y {
            return (top, 0);
        }
        let row = top + usize::from((y - a.y).min(a.height.saturating_sub(1)));
        let last_row = match &self.source {
            Source::Reader(doc) => doc.lines.len().saturating_sub(1),
            Source::Screen(_) => usize::MAX,
        };
        if y >= a.bottom() || row > last_row {
            return (row.min(last_row), last_col);
        }
        (row, x.saturating_sub(a.x).min(last_col))
    }

    /// Moves the free end to the pointer.
    pub(crate) fn extend(&mut self, at: (u16, u16), scroll: usize) {
        self.pointer = at;
        self.head = self.point(at, scroll);
    }

    /// Moves the free end after the reader scrolled under the pointer.
    pub(crate) fn scrolled(&mut self, scroll: usize) {
        self.head = self.point(self.pointer, scroll);
    }

    /// Lines to scroll while the pointer is held past the reader's edge.
    pub(crate) fn pull(&self) -> isize {
        if !self.dragging || !self.in_reader() {
            0
        } else if self.pointer.1 < self.area.y {
            -1
        } else if self.pointer.1 >= self.area.bottom() {
            1
        } else {
            0
        }
    }

    pub(crate) fn schedule_scroll(&mut self, now: Timestamp) {
        let step = SignedDuration::try_from(SCROLL_EVERY).unwrap_or_default();
        self.scroll_at = now.checked_add(step).ok();
    }

    /// Both ends in reading order.
    pub(crate) fn ends(&self) -> (Point, Point) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// The selected columns of `row`, end excluded.
    pub(crate) fn columns(&self, row: usize) -> Option<(u16, u16)> {
        let (start, end) = self.ends();
        if row < start.0 || row > end.0 {
            return None;
        }
        let from = if row == start.0 { start.1 } else { 0 };
        let to = if row == end.0 {
            end.1 + 1
        } else {
            self.area.width
        };
        Some((from, to))
    }

    /// Takes over a rebuilt document. False when the selected lines are no
    /// longer the same.
    pub(crate) fn follow(&mut self, doc: &Arc<ReaderDoc>) -> bool {
        let (start, end) = self.ends();
        let Source::Reader(old) = &mut self.source else {
            return true;
        };
        if Arc::ptr_eq(old, doc) {
            return true;
        }
        let same = old.thread == doc.thread
            && old.width == doc.width
            && match (
                old.lines.get(start.0..=end.0),
                doc.lines.get(start.0..=end.0),
            ) {
                (Some(a), Some(b)) => a.iter().map(|l| l.text()).eq(b.iter().map(|l| l.text())),
                _ => false,
            };
        *old = Arc::clone(doc);
        same
    }
}

/// The cells of one buffer row that belong to a selection of the columns
/// `from..to` of `area`. A wide character counts when either half does.
pub(crate) fn row_cells(
    buf: &Buffer,
    area: Rect,
    y: u16,
    from: u16,
    to: u16,
) -> impl Iterator<Item = (u16, u16)> + '_ {
    let end = area.right().min(buf.area.right());
    let mut x = area.x;
    std::iter::from_fn(move || {
        while x < end {
            let w = (width(buf[(x, y)].symbol()) as u16).max(1);
            let (at, col) = (x, x - area.x);
            x += w;
            if col < to && col + w > from {
                return Some((at, w));
            }
        }
        None
    })
}

/// Puts copied rows together, undoing wraps.
#[derive(Debug, Default)]
pub(crate) struct Joiner {
    out: String,
    rows: usize,
}

impl Joiner {
    /// Adds a row. `margin` is how many leading blanks are layout, and
    /// `join` says the row continues the one above.
    pub(crate) fn push(
        &mut self,
        buf: &Buffer,
        area: Rect,
        y: u16,
        (from, to): (u16, u16),
        margin: usize,
        join: Option<Join>,
    ) {
        let join = join.filter(|_| self.rows > 0);
        let blanks = (area.x..area.right())
            .take(margin)
            .take_while(|x| buf[(*x, y)].symbol() == " ")
            .count();
        let skip = blanks + join.map_or(0, |j| j.prefix);
        let from = from.max(skip.min(usize::from(u16::MAX)) as u16);
        let mut text = String::new();
        for (x, _) in row_cells(buf, area, y, from, to) {
            text.push_str(buf[(x, y)].symbol());
        }
        if self.rows > 0 {
            match join {
                Some(j) if j.space => self.out.push(' '),
                Some(_) => {}
                None => self.out.push('\n'),
            }
        }
        self.out.push_str(text.trim_end());
        self.rows += 1;
    }

    pub(crate) fn finish(self) -> String {
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Style;

    fn buffer(rows: &[&str]) -> Buffer {
        let mut b = Buffer::empty(Rect::new(0, 0, 12, rows.len() as u16));
        for (y, r) in rows.iter().enumerate() {
            b.set_string(0, y as u16, r, Style::new());
        }
        b
    }

    fn screen(area: Rect, from: (u16, u16), to: (u16, u16)) -> Selection {
        let area = TextArea {
            rect: area,
            reader: false,
        };
        let mut s = Selection::new(area, from, Screen::Mail, &Arc::default(), 0);
        s.extend(to, 0);
        s
    }

    #[test]
    fn a_selection_stays_in_its_area_in_either_direction() {
        let area = Rect::new(10, 5, 20, 4);
        let s = screen(area, (15, 6), (90, 7));
        assert_eq!(s.columns(0), None);
        assert_eq!(s.columns(1), Some((5, 20)));
        assert_eq!(s.columns(2), Some((0, 20)));
        assert_eq!(s.columns(3), None);
        let back = screen(area, (15, 6), (0, 0));
        assert_eq!(back.ends(), ((0, 0), (1, 5)));
        assert_eq!(back.columns(1), Some((0, 6)));
        // Past the bottom takes the rest of the area.
        let down = screen(area, (15, 6), (11, 60));
        assert_eq!(down.ends(), ((1, 5), (3, 19)));
    }

    #[test]
    fn clickable_things_forgive_one_cell() {
        let press = |target| Press { x: 5, y: 5, target };
        assert!(press(None).is_drag(6, 5));
        assert!(!press(None).is_drag(5, 5));
        let link = press(Some(HitTarget::Link("https://example.com".into())));
        assert!(!link.is_drag(6, 4));
        assert!(link.is_drag(7, 5));
    }

    #[test]
    fn wide_characters_are_whole() {
        let b = buffer(&["a中文b"]);
        let area = b.area;
        let text = |from, to| -> String {
            row_cells(&b, area, 0, from, to)
                .map(|(x, _)| b[(x, 0)].symbol())
                .collect()
        };
        assert_eq!(text(0, 2), "a中");
        assert_eq!(text(2, 4), "中文");
        assert_eq!(text(5, 6), "b");
    }

    #[test]
    fn rows_join_where_the_wrap_was() {
        let b = buffer(&["   > one", "   > two", "   > thr", "     ee", "   end  "]);
        let join = |space, prefix| Some(Join { space, prefix });
        let mut j = Joiner::default();
        let joins = [
            // Nothing above the first row to join.
            join(true, 2),
            join(true, 2),
            join(true, 2),
            join(false, 2),
            None,
        ];
        for (y, join) in joins.into_iter().enumerate() {
            j.push(&b, b.area, y as u16, (0, 12), 3, join);
        }
        assert_eq!(j.finish(), "> one two three\nend");
    }
}
