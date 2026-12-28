//! Opening links in the default browser, and starting a program the user picked.

/// Opens an https link with `xdg-open`. Anything else is refused, so a page or a release can never make Orbit run a file.
pub fn open_url(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    std::process::Command::new("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

/// Starts the program at the full path `exe`, from its own folder, with no arguments and no shell.
pub fn run_app(exe: &str) -> bool {
    let p = std::path::Path::new(exe);
    if !p.is_absolute() {
        return false;
    }
    std::process::Command::new(p)
        .current_dir(p.parent().unwrap_or(p))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

/// Use only visible, installed desktop entries. Never interpret the name as a command.
pub fn launch_installed(name: &str, active: impl Fn() -> bool) -> bool {
    use gio::prelude::*;
    let apps: Vec<_> = gio::AppInfo::all()
        .into_iter()
        .filter(|a| a.should_show())
        .collect();
    let labels: Vec<_> = apps.iter().map(|a| a.display_name()).collect();
    orbit_core::agent::installed_app_index(name, labels.iter().map(|s| s.as_str()))
        .is_some_and(|i| active() && apps[i].launch(&[], None::<&gio::AppLaunchContext>).is_ok())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_https_is_opened() {
        assert!(!super::open_url("file:///etc/passwd"));
        assert!(!super::open_url("/usr/bin/xterm"));
    }

    #[test]
    fn only_a_full_path_runs() {
        assert!(!super::run_app("xterm"));
        assert!(!super::run_app("/no/such/program"));
    }
}
