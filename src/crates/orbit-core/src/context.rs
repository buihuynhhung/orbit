//! Fork: what the user is looking at (the app and the window in front), told to the model so it understands the text.
//! Only the program name and the window title, cleaned and shortened; nothing is sent when the setting is off.

const MAX_TITLE: usize = 160;

/// Orbit's own windows are never the context.
fn is_self(app: &str) -> bool {
    let a = app.to_ascii_lowercase();
    a == "orbit" || a.starts_with("orbit-rs")
}

fn clean(s: &str, max: usize) -> String {
    let one_line: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let squeezed = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = squeezed.chars().take(max).collect();
    if squeezed.chars().count() > max {
        out.push('…');
    }
    out
}

/// One line for the model, or None when there is nothing useful to say.
pub fn note(app: &str, title: &str) -> Option<String> {
    WindowContext::new(app, title).map(|c| c.note())
}

/// Preserve the field boundaries even when a window title contains quotes.
#[derive(Clone)]
pub struct WindowContext {
    // Match exclusions against the full identity, before display trimming.
    pub(crate) program: String,
    pub(crate) app: String,
    pub(crate) title: String,
}

impl WindowContext {
    pub fn new(app: &str, title: &str) -> Option<Self> {
        let program = app.to_owned();
        let app = clean(app, 60);
        if app.is_empty() || is_self(&app) {
            return None;
        }
        Some(Self {
            program,
            app,
            title: clean(title, MAX_TITLE),
        })
    }

    pub fn note(&self) -> String {
        let (app, title) = (&self.app, &self.title);
        if app.is_empty() {
            format!("The user is working in a window titled \"{title}\".")
        } else if title.is_empty() {
            format!("The user is working in the app \"{app}\".")
        } else {
            format!("The user is working in the app \"{app}\", window \"{title}\".")
        }
    }
}

/// A request prompt with the context in front. The context only helps the model understand the text; it is not the task.
pub fn with_note(prompt: &str, note: Option<&str>) -> String {
    match note {
        Some(n) => format!("<context>\n{n} Use this only to understand the text; do not mention it unless asked.\n</context>\n\n{prompt}"),
        None => prompt.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes() {
        assert_eq!(
            note("chrome", "Inbox - Mail").as_deref(),
            Some("The user is working in the app \"chrome\", window \"Inbox - Mail\".")
        );
        assert_eq!(
            note("code", "").as_deref(),
            Some("The user is working in the app \"code\".")
        );
        assert_eq!(note("", "x"), None);
        assert_eq!(note("Orbit-RS", "Chat"), None);
        assert_eq!(note("orbit", "Chat"), None);
    }

    #[test]
    fn titles_are_one_short_line() {
        let n = note("notepad", "a\nb\tc").unwrap();
        assert!(n.contains("\"a b c\""));
        let long = "x".repeat(400);
        let n = note("notepad", &long).unwrap();
        assert!(n.chars().count() < 260 && n.contains('…'));
    }

    #[test]
    fn prompt_gets_context_in_front() {
        assert_eq!(with_note("Explain", None), "Explain");
        let p = with_note("Explain", Some("The user is working in the app \"x\"."));
        assert!(p.starts_with("<context>\n") && p.ends_with("\n\nExplain"));
    }
}
