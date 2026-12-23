//! Copying text.
//!
//! OSC 52 asks the terminal to do it, which also works over SSH. But
//! nothing answers: tmux drops the request by default, some terminals do
//! not know it, and mejl cannot tell. So on the user's own machine mejl
//! also gives the text to the desktop clipboard itself.

use std::io::Write;

use super::osc;

/// The clipboard of the desktop mejl runs on.
pub trait SystemClipboard {
    /// Puts text on it.
    fn set(&mut self, text: &str) -> Result<(), String>;
}

/// The real one: Wayland, X11, macOS or Windows.
///
/// On Wayland and X11 the program that copied serves every paste, so this
/// lives as long as the app. After mejl quits the text stays when a
/// clipboard manager or the terminal has it too.
#[derive(Default)]
pub struct Desktop {
    /// Opened by the first copy, so starting mejl does not wait for it.
    open: Option<arboard::Clipboard>,
}

impl SystemClipboard for Desktop {
    fn set(&mut self, text: &str) -> Result<(), String> {
        let mut clipboard = match self.open.take() {
            Some(c) => c,
            None => arboard::Clipboard::new().map_err(|e| e.to_string())?,
        };
        clipboard.set_text(text).map_err(|e| e.to_string())?;
        // Kept only when it worked, so a lost connection is opened again.
        self.open = Some(clipboard);
        Ok(())
    }
}

/// Copies `text` through the desktop, when there is one, and the terminal.
/// Fails when neither took it.
pub fn copy(
    out: &mut impl Write,
    system: Option<&mut dyn SystemClipboard>,
    text: &str,
) -> Result<(), String> {
    let on_desktop = system.is_some_and(|s| match s.set(text) {
        Ok(()) => true,
        Err(error) => {
            // Normal without a desktop session, such as on a text console.
            tracing::debug!(%error, "no desktop clipboard");
            false
        }
    });
    // The terminal goes last: it then owns the text, and outlives mejl.
    let sent = osc::osc52_copy(text)
        .map_err(|e| e.to_string())
        .and_then(|seq| {
            out.write_all(seq.as_bytes())
                .and_then(|()| out.flush())
                .map_err(|e| format!("cannot write to the terminal: {e}"))
        });
    if on_desktop { Ok(()) } else { sent }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        works: bool,
        text: Option<String>,
    }

    impl SystemClipboard for Fake {
        fn set(&mut self, text: &str) -> Result<(), String> {
            if !self.works {
                return Err("no display".into());
            }
            self.text = Some(text.to_owned());
            Ok(())
        }
    }

    fn fake(works: bool) -> Fake {
        Fake { works, text: None }
    }

    #[test]
    fn text_goes_to_the_desktop_and_the_terminal() {
        let (mut out, mut desktop) = (Vec::new(), fake(true));
        copy(&mut out, Some(&mut desktop), "hi").unwrap();
        assert_eq!(desktop.text.as_deref(), Some("hi"));
        assert_eq!(out, b"\x1b]52;c;aGk=\x1b\\");
    }

    #[test]
    fn the_terminal_is_enough_without_a_desktop() {
        for desktop in [None, Some(&mut fake(false) as &mut dyn SystemClipboard)] {
            let mut out = Vec::new();
            copy(&mut out, desktop, "hi").unwrap();
            assert_eq!(out, b"\x1b]52;c;aGk=\x1b\\");
        }
    }

    #[test]
    fn long_text_needs_the_desktop() {
        let long = "a".repeat(osc::OSC52_MAX_BYTES + 1);
        let (mut out, mut desktop) = (Vec::new(), fake(true));
        copy(&mut out, Some(&mut desktop), &long).unwrap();
        assert_eq!(desktop.text.as_deref(), Some(long.as_str()));
        assert!(out.is_empty());
        let e = copy(&mut out, Some(&mut fake(false)), &long).unwrap_err();
        assert!(e.contains("too much"), "{e}");
    }
}
