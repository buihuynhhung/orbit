//! Opening links in the default browser, and starting a program the user picked.
use windows::core::{w, PCWSTR};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Opens an https link. Anything else is refused, so a page or a release can never make Orbit run a file.
pub fn open_url(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let u: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the buffer is NUL-terminated and outlives the call.
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(u.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

/// Starts the .exe at the full path `exe`, from its own folder, with no arguments. Anything else is refused.
/// ShellExecute rather than CreateProcess, so a program that needs administrator rights gets the usual prompt.
pub fn run_app(exe: &str) -> bool {
    let p = std::path::Path::new(exe);
    if !p.is_absolute() || !exe.to_ascii_lowercase().ends_with(".exe") {
        return false;
    }
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(std::iter::once(0)).collect()
    };
    let (file, dir) = (
        wide(p.as_os_str()),
        wide(p.parent().unwrap_or(p).as_os_str()),
    );
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR(dir.as_ptr()),
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

/// Resolve fixed Companion programs against Windows itself, never PATH or the working directory.
fn system_directory() -> Option<std::path::PathBuf> {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 260];
    // SAFETY: the API receives the capacity of this writable slice and retains no pointer.
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(String::from_utf16(&buf[..len]).ok()?.into())
}

/// Resolve a single user-specified application, never a command line or a search result.
pub fn launch_installed(name: &str, active: impl Fn() -> bool) -> bool {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    let builtin = match name {
        "notepad" => Some("notepad.exe"),
        "calculator" | "calc" | "máy tính" => Some("calc.exe"),
        "paint" | "mspaint" => Some("mspaint.exe"),
        _ => None,
    };
    if let Some(path) = builtin
        .and_then(|exe| system_directory().map(|d| d.join(exe)))
        .filter(|p| p.is_file())
    {
        return active() && path.to_str().is_some_and(run_app);
    }
    // SAFETY: this worker owns its COM apartment. All interfaces drop before CoUninitialize.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return false;
        }
        let result = launch_from_folder(name, active);
        CoUninitialize();
        result.unwrap_or(false)
    }
}

fn launch_from_folder(name: &str, active: impl Fn() -> bool) -> windows::core::Result<bool> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, BHID_SFUIObject, IContextMenu, IEnumShellItems, IShellItem,
        SHCreateItemFromParsingName, CMINVOKECOMMANDINFO, SIGDN_NORMALDISPLAY,
    };
    // SAFETY: called on an initialized STA. Next writes one item at a time. Shell display
    // strings are copied and released here. The verb is static and takes no parameters.
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut apps = Vec::new();
        loop {
            if !active() {
                return Ok(false);
            }
            let mut slot = [None];
            items.Next(&mut slot, None)?;
            let Some(item) = slot[0].take() else { break };
            let label = item.GetDisplayName(SIGDN_NORMALDISPLAY)?;
            let text = label.to_string();
            CoTaskMemFree(Some(label.0.cast()));
            apps.push((text?, item));
        }
        let Some(index) = orbit_core::agent::installed_app_index(
            name,
            apps.iter().map(|(label, _)| label.as_str()),
        ) else {
            return Ok(false);
        };
        let menu: IContextMenu = apps[index].1.BindToHandler(None, &BHID_SFUIObject)?;
        if !active() {
            return Ok(false);
        }
        menu.InvokeCommand(&CMINVOKECOMMANDINFO {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
            lpVerb: windows::core::s!("open"),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        })?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_programs_resolve_without_launching() {
        let dir = system_directory().unwrap();
        assert!(dir.is_absolute() && dir.is_dir());
        assert!(!launch_installed("notepad", || false));
    }

    #[test]
    #[ignore = "requires the Windows AppsFolder shell namespace"]
    fn enumerate_apps_without_opening_or_logging_any_entry() {
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        // SAFETY: this test owns the apartment. An empty query cannot match an application.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let result = launch_from_folder("", || true);
            CoUninitialize();
            assert!(!result.unwrap());
        }
    }

    #[test]
    fn only_https_links_open() {
        assert!(!open_url("file:///C:/Windows/System32/calc.exe"));
        assert!(!open_url("http://example.com"));
        assert!(!open_url("calc.exe"));
    }

    #[test]
    fn only_a_full_path_to_an_exe_runs() {
        assert!(!run_app("calc.exe"));
        assert!(!run_app(r"C:\Windows\System32\cmd.bat"));
        assert!(!run_app("https://example.com"));
    }
}
