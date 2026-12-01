use anyhow::{Result, bail};
use crossterm::{clipboard::CopyToClipboard, execute};
use std::io::{self, IsTerminal};

#[derive(Default)]
pub struct TextClipboard {
    system: Option<arboard::Clipboard>,
    internal: Option<String>,
}

fn internal_only() -> bool {
    cfg!(test) || std::env::var("POSTRUST_CLIPBOARD").as_deref() == Ok("internal")
}

impl TextClipboard {
    pub fn copy(&mut self, text: String) -> Option<&'static str> {
        let stdout = io::stdout();
        let sent = !internal_only()
            && stdout.is_terminal()
            && execute!(stdout.lock(), CopyToClipboard::to_clipboard_from(&text)).is_ok();
        self.internal = Some(text);
        // The terminal does not acknowledge clipboard writes.
        (!sent).then_some("Copied to internal clipboard")
    }

    pub fn paste(&mut self) -> Result<String> {
        if self.system.is_none() && !internal_only() {
            self.system = arboard::Clipboard::new().ok();
        }
        if let Some(system) = &mut self.system
            && let Ok(text) = system.get_text()
        {
            return Ok(text);
        }
        if let Some(text) = &self.internal {
            return Ok(text.clone());
        }
        bail!(
            "Clipboard unavailable or empty. Copy inside postrust first, or use your terminal's paste shortcut"
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headless_clipboard_preserves_multiline_unicode_and_empty_text() {
        let mut c = TextClipboard::default();
        assert!(c.paste().is_err());
        assert_eq!(
            c.copy("hello 🌍\nline two".into()),
            Some("Copied to internal clipboard")
        );
        assert_eq!(c.paste().unwrap(), "hello 🌍\nline two");
        c.copy(String::new());
        assert_eq!(c.paste().unwrap(), "");
    }
}
