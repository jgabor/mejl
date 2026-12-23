//! Selecting text with the mouse and copying it.

mod common;

use std::time::Duration;

use common::{Harness, now};
use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use jiff::SignedDuration;
use mejl_ui::{
    AccountView, BodyView, Cmd, Event, Focus, MailboxRole, MemoryData, Msg, NewEmail, Participant,
    Screen, UiConfig, update,
};
use ratatui::style::Modifier;

const LEFT: MouseButton = MouseButton::Left;

fn at(hs: &Harness, needle: &str) -> (u16, u16) {
    hs.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{}", hs.text()))
}

/// The last cell of `needle`.
fn end(hs: &Harness, needle: &str) -> (u16, u16) {
    let (x, y) = at(hs, needle);
    (x + mejl_ui::text::width(needle) as u16 - 1, y)
}

fn drag(hs: &mut Harness, from: (u16, u16), to: (u16, u16)) -> Vec<Cmd> {
    let mut cmds = hs.mouse(MouseEventKind::Down(LEFT), from.0, from.1);
    cmds.extend(hs.mouse(MouseEventKind::Drag(LEFT), to.0, to.1));
    cmds.extend(hs.mouse(MouseEventKind::Up(LEFT), to.0, to.1));
    cmds
}

fn copied(cmds: &[Cmd]) -> Option<String> {
    cmds.iter().find_map(|c| match c {
        Cmd::CopyToClipboard(t) => Some(t.clone()),
        _ => None,
    })
}

/// Drags and presses Ctrl+C.
fn take(hs: &mut Harness, from: (u16, u16), to: (u16, u16)) -> String {
    assert_eq!(copied(&drag(hs, from, to)), None, "release does not copy");
    copied(&hs.keys("ctrl-c")).unwrap_or_else(|| panic!("nothing copied:\n{}", hs.text()))
}

fn reversed(hs: &Harness, (x, y): (u16, u16)) -> bool {
    hs.buffer()[(x, y)].modifier.contains(Modifier::REVERSED)
}

/// One message with this body.
fn message(text: Option<&str>, html: Option<&str>, w: u16, h: u16) -> Harness {
    let mut d = MemoryData::new(AccountView {
        name: "Mira Holt".into(),
        email: "mira@example.org".into(),
    });
    d.add_mailbox("in", None, "Inbox", Some(MailboxRole::Inbox), 0);
    let mut e = NewEmail::new(
        "e0",
        "t0",
        Participant::new("Juniper Tran", "juniper@garden.example.com"),
        "Plot rota",
        now(),
        "in",
    );
    e.to = vec![Participant::new("Mira Holt", "mira@example.org")];
    d.add_email(e);
    d.add_body(BodyView {
        email_id: "e0".into(),
        text: text.map(Into::into),
        html: html.map(Into::into),
        attachments: Vec::new(),
        headers: Vec::new(),
    });
    Harness::with(d, UiConfig::default(), w, h)
}

const PROSE: &str = "The garden club meets on Thursday to agree on the plot rota, and \
    everyone who wants a plot by the river should write to Imogen before then.";

#[test]
fn a_drag_in_the_reader_stays_in_the_reader() {
    let mut hs = Harness::demo(160, 40);
    let from = at(&hs, "Swapping Saturday");
    // The end is over the list, left of the reader.
    let (_, y) = at(&hs, "The compost");
    let text = take(&mut hs, from, (40, y));
    // A blank line, and the margin of the last one.
    assert_eq!(
        text,
        "Swapping Saturday works for me, can you take the 14th instead? \
         Then Owen covers the 21st and we are set.\n\n"
    );
    assert!(hs.text().contains("Copied"));
    // Backwards gives the same text.
    let (from, to) = (at(&hs, "Swapping Saturday"), end(&hs, "we are set."));
    assert_eq!(take(&mut hs, to, from), text.trim_end());
}

#[test]
fn the_selection_shows_until_a_key_and_ctrl_c_copies_once() {
    let mut hs = Harness::demo(160, 40);
    let (from, to) = (at(&hs, "Saturday"), end(&hs, "Saturday"));
    assert!(!reversed(&hs, from));
    drag(&mut hs, from, to);
    assert!(reversed(&hs, from) && reversed(&hs, to));
    assert!(!reversed(&hs, (to.0 + 1, to.1)));
    assert_eq!(copied(&hs.keys("ctrl-c")).as_deref(), Some("Saturday"));
    assert!(!reversed(&hs, from));
    assert_eq!(copied(&hs.keys("ctrl-c")), None);
}

#[test]
fn text_on_the_cursor_row_shows_as_selected() {
    let mut hs = Harness::demo(160, 40);
    let (from, to) = (at(&hs, "Juniper Tran (3)"), end(&hs, "Juniper Tran (3)"));
    assert!(reversed(&hs, from), "the cursor row is reversed");
    drag(&mut hs, from, to);
    assert!(!reversed(&hs, from));
    assert!(reversed(&hs, (to.0 + 1, to.1)));
    assert_eq!(
        copied(&hs.keys("ctrl-c")).as_deref(),
        Some("Juniper Tran (3)")
    );
}

#[test]
fn esc_only_clears_and_other_keys_still_work() {
    let mut hs = Harness::demo(160, 40);
    let (from, to) = (at(&hs, "Saturday"), end(&hs, "Saturday"));
    hs.keys("enter");
    assert_eq!(hs.state.focus(), Focus::Reader);
    let (from2, to2) = (at(&hs, "Saturday"), end(&hs, "Saturday"));
    drag(&mut hs, from2, to2);
    let before = hs.text();
    hs.keys("esc");
    assert!(!reversed(&hs, from2));
    assert_eq!(hs.text(), before, "the reader is still open");

    let mut hs = Harness::demo(160, 40);
    drag(&mut hs, from, to);
    hs.keys("j");
    assert_eq!(hs.state.list().cursor(), 1);
    assert_eq!(copied(&hs.keys("ctrl-c")), None);
}

#[test]
fn clicks_and_resizes_clear_the_selection() {
    let mut hs = Harness::demo(160, 40);
    let (from, to) = (at(&hs, "Saturday"), end(&hs, "Saturday"));
    drag(&mut hs, from, to);
    hs.click(40, 5);
    assert_eq!(hs.state.list().cursor(), 2);
    assert_eq!(copied(&hs.keys("ctrl-c")), None);

    let mut hs = Harness::demo(160, 40);
    drag(&mut hs, from, to);
    hs.mouse(MouseEventKind::Down(MouseButton::Right), 40, 5);
    assert_eq!(copied(&hs.keys("ctrl-c")), None);

    let mut hs = Harness::demo(160, 40);
    drag(&mut hs, from, to);
    hs.resize(150, 40);
    assert_eq!(copied(&hs.keys("ctrl-c")), None);
}

#[test]
fn a_drag_does_not_click_and_a_slip_still_does() {
    let mut hs = Harness::demo(160, 40);
    let url = "https://garden.example.com/rota";
    let (from, to) = (at(&hs, url), end(&hs, url));
    let cmds = drag(&mut hs, from, to);
    assert!(!cmds.iter().any(|c| matches!(c, Cmd::OpenUrl(_))));
    assert_eq!(copied(&hs.keys("ctrl-c")).as_deref(), Some(url));
    // A message header does not collapse under a drag.
    let (from, to) = (
        at(&hs, "juniper@garden"),
        end(&hs, "juniper@garden.example.com"),
    );
    assert_eq!(take(&mut hs, from, to), "juniper@garden.example.com");
    assert!(hs.find("Swapping Saturday").is_some());

    let (x, y) = at(&hs, url);
    assert_eq!(hs.mouse(MouseEventKind::Down(LEFT), x, y), []);
    let mut cmds = hs.mouse(MouseEventKind::Drag(LEFT), x + 1, y);
    cmds.extend(hs.mouse(MouseEventKind::Up(LEFT), x + 1, y));
    assert!(cmds.contains(&Cmd::OpenUrl(url.into())), "{cmds:?}");
}

#[test]
fn a_drag_and_its_release_need_no_frame_between_them() {
    let mut hs = Harness::demo(160, 40);
    let (from, to) = (at(&hs, "Saturday"), end(&hs, "works for me"));
    for (kind, (x, y)) in [
        (MouseEventKind::Down(LEFT), from),
        (MouseEventKind::Up(LEFT), to),
    ] {
        let ev = MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        update(&mut hs.state, &hs.data, Event::Mouse(ev));
    }
    let cmds = update(
        &mut hs.state,
        &hs.data,
        Event::Key(common::key_event("ctrl-c")),
    );
    assert_eq!(copied(&cmds).as_deref(), Some("Saturday works for me"));
}

#[test]
fn copy_on_select_copies_on_release_and_keeps_the_highlight() {
    let config = UiConfig {
        copy_on_select: true,
        ..UiConfig::default()
    };
    let mut hs = Harness::with(MemoryData::demo(now()), config, 160, 40);
    let (from, to) = (at(&hs, "Saturday"), end(&hs, "Saturday"));
    let cmds = drag(&mut hs, from, to);
    assert_eq!(copied(&cmds).as_deref(), Some("Saturday"));
    assert!(hs.text().contains("Copied"));
    assert!(reversed(&hs, from));
    // Blank cells and plain clicks leave the clipboard alone.
    let (x, y) = at(&hs, "Swapping Saturday");
    assert_eq!(copied(&drag(&mut hs, (x, y - 1), (x + 9, y - 1))), None);
    assert_eq!(copied(&hs.click(x, y)), None);
}

#[test]
fn list_sidebar_and_status_text_can_be_copied() {
    let mut hs = Harness::demo(160, 40);
    let (from, to) = (at(&hs, "Owen Castillo"), end(&hs, "Re: Your order"));
    let text = take(&mut hs, from, to);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].starts_with("Owen Castillo") && lines[0].ends_with("13:47"));
    assert!(lines[1].ends_with("Re: Your order"));
    assert_eq!(hs.state.list().cursor(), 0, "the drag did not select a row");

    let (from, to) = (at(&hs, "Newsletters"), end(&hs, "Receipts"));
    assert_eq!(take(&mut hs, from, to), "Newsletters        5\n Receipts");

    let (from, to) = (at(&hs, "mira@example.org"), end(&hs, "214 conversations"));
    assert_eq!(
        take(&mut hs, from, to),
        "mira@example.org   Inbox  12 unread, 214 conversations"
    );
    // The subject in the pane title.
    let title = "Re: Garden club plot rota";
    let to = (158, 1);
    let x = (100..158)
        .find(|x| hs.buffer()[(*x, 1)].symbol() == "R")
        .unwrap();
    assert!(take(&mut hs, (x, 1), to).starts_with(title));
}

#[test]
fn wrapped_paragraphs_and_urls_come_back_whole() {
    let url = format!("https://example.com/{}", "abcdefghij/".repeat(12));
    let text = format!("{PROSE}\n\n> {PROSE}\n\nSee {url} for more.");
    let html = format!("<p>{PROSE}</p><ul><li>{PROSE}</li></ul><p>Bye<br>Imogen</p>");
    for keys in ["", "enter o"] {
        let mut hs = message(Some(&text), None, 120, 36);
        hs.keys(keys);
        let (from, to) = (at(&hs, "The garden"), end(&hs, "for more."));
        assert!(to.1 > from.1 + 6, "it is wrapped");
        // The footnote marker is part of the text on screen.
        let want = format!("{PROSE}\n\n> {PROSE}\n\nSee {url}[1] for more.");
        assert_eq!(take(&mut hs, from, to), want, "{keys}");

        let mut hs = message(None, Some(&html), 120, 36);
        hs.keys(keys);
        let from = at(&hs, "The garden");
        let last = (0..36)
            .rev()
            .find_map(|y| {
                let line: String = (from.0..from.0 + 6)
                    .map(|x| hs.buffer()[(x, y)].symbol())
                    .collect();
                (line == "Imogen").then_some((from.0 + 5, y))
            })
            .expect("the last line");
        let want = format!("{PROSE}\n* {PROSE}\n\nBye\nImogen");
        assert_eq!(take(&mut hs, from, last), want, "{keys}");
    }
}

#[test]
fn wide_characters_are_copied_once_and_whole() {
    let mut hs = message(Some("会議の議事録 ok"), None, 160, 40);
    let (x, y) = at(&hs, "会議");
    // From the right half of the first to the left half of the third.
    assert_eq!(take(&mut hs, (x + 1, y), (x + 4, y)), "会議の");
}

fn long(lines: usize) -> Harness {
    let body: Vec<String> = (1..=lines).map(|i| format!("line {i}.")).collect();
    message(Some(&body.join("\n")), None, 160, 40)
}

#[test]
fn a_selection_can_scroll_past_the_screen() {
    let mut hs = long(100);
    let (x, y) = at(&hs, "line 1.");
    hs.mouse(MouseEventKind::Down(LEFT), x, y);
    hs.mouse(MouseEventKind::Drag(LEFT), x + 3, y + 2);
    // The wheel scrolls under the pointer and takes the end along.
    for _ in 0..20 {
        hs.mouse(MouseEventKind::ScrollDown, x + 3, y + 2);
    }
    assert!(hs.find("line 1.").is_none());
    hs.mouse(MouseEventKind::Up(LEFT), x + 6, y + 2);
    // Scrolling after the release keeps the selection.
    hs.mouse(MouseEventKind::ScrollUp, x + 3, y + 2);
    let text = copied(&hs.keys("ctrl-c")).unwrap();
    let want: Vec<String> = (1..=62).map(|i| format!("line {i}.")).collect();
    assert_eq!(text.lines().count(), 63);
    assert!(text.starts_with(&want.join("\n")), "{text}");
}

#[test]
fn a_drag_held_past_the_edge_scrolls_with_the_clock() {
    let mut hs = long(100);
    let (x, y) = at(&hs, "line 1.");
    let bottom = hs.state.layout().reader.unwrap().bottom();
    hs.mouse(MouseEventKind::Down(LEFT), x, y);
    hs.mouse(MouseEventKind::Drag(LEFT), x, bottom + 1);
    assert_eq!(hs.state.reader().scroll(), 1);
    let step = SignedDuration::try_from(Duration::from_millis(50)).unwrap();
    let due = now().checked_add(step).unwrap();
    assert_eq!(hs.state.next_wakeup(), Some(due));
    // A tick that is early, for something else, does nothing.
    hs.event(Event::Msg(Msg::Tick));
    assert_eq!(hs.state.reader().scroll(), 1);
    for n in 2..200 {
        hs.clock.advance(step);
        hs.event(Event::Msg(Msg::Tick));
        if hs.state.next_wakeup().is_none() {
            break;
        }
        assert_eq!(hs.state.reader().scroll(), n);
    }
    assert!(hs.find("line 100.").is_some(), "stops at the end");
    hs.mouse(MouseEventKind::Up(LEFT), x, bottom + 1);
    let text = copied(&hs.keys("ctrl-c")).unwrap();
    assert!(text.starts_with("line 1.\nline 2."));
    assert!(text.contains("line 100."));
}

#[test]
fn the_wheel_clears_a_list_selection() {
    let mut hs = Harness::demo(160, 40);
    let (from, to) = (at(&hs, "Owen Castillo"), end(&hs, "Owen Castillo"));
    drag(&mut hs, from, to);
    hs.mouse(MouseEventKind::ScrollDown, from.0, from.1);
    assert_eq!(copied(&hs.keys("ctrl-c")), None);
}

#[test]
fn a_changed_body_clears_the_selection_and_a_rebuilt_one_does_not() {
    let mut hs = message(Some("first version"), None, 160, 40);
    let (from, to) = (at(&hs, "first"), end(&hs, "first"));
    let rendered = |text: &str| {
        let body = BodyView {
            email_id: "e0".into(),
            text: Some(text.into()),
            html: None,
            attachments: Vec::new(),
            headers: Vec::new(),
        };
        let width = 56;
        Event::Msg(Msg::BodyRendered {
            email_id: "e0".into(),
            prefer_html: false,
            body: Box::new(mejl_ui::render_body(&body, width, false)),
        })
    };
    drag(&mut hs, from, to);
    hs.event(rendered("first version"));
    assert_eq!(copied(&hs.keys("ctrl-c")).as_deref(), Some("first"));
    drag(&mut hs, from, to);
    hs.event(rendered("other words"));
    assert!(hs.find("other words").is_some());
    assert_eq!(copied(&hs.keys("ctrl-c")), None);
}

#[test]
fn popups_side_panel_and_compose_have_their_own_text() {
    let mut hs = Harness::demo(160, 40);
    hs.keys("?");
    let (x, y) = at(&hs, "type to filter");
    let text = take(&mut hs, (x, y), (159, y + 3));
    assert!(text.starts_with("type to filter\n"));
    let popup = hs.state.layout().frame.width;
    assert!(text.lines().all(|l| l.chars().count() < usize::from(popup)));
    assert!(!text.contains('\u{2502}'), "no borders: {text}");
    assert!(!hs.state.overlays().is_empty(), "the popup stays open");

    let mut hs = Harness::demo(120, 36);
    hs.keys("j j enter");
    let from = at(&hs, "Larkspur shop");
    let text = take(&mut hs, from, (from.0 + 30, from.1 + 1));
    assert_eq!(text, "Larkspur shop\n   site     shop.example.com");

    let mut hs = Harness::demo(120, 36);
    hs.keys("c tab tab tab");
    assert_eq!(*hs.state.screen(), Screen::Compose);
    hs.event(Event::Paste("some words\nmore words".into()));
    let (from, to) = (at(&hs, "some words"), end(&hs, "more words"));
    assert_eq!(take(&mut hs, from, to), "some words\nmore words");
    assert!(hs.text().contains("some words"), "Ctrl+C did not edit");
}
