//! The system's Open dialog, to pick a song: Windows' own, and on Linux the desktop's
//! (through its portal, `org.freedesktop.portal.FileChooser`). Elsewhere there's none.
//!
//! It waits for the user, so it's run on a thread of its own.

use std::path::PathBuf;

/// The dialog's title.
const TITLE: &str = "Open a song";

/// Whether there's a dialog here.
pub const AVAILABLE: bool = cfg!(any(windows, target_os = "linux"));

/// Why there's no dialog on Linux, for the user.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const NO_CHOOSER: &str = "There's no file chooser to pick it with. Undavi asks the \
    desktop for one, through xdg-desktop-portal, and none answered. Install \
    xdg-desktop-portal and a portal that has a file chooser, such as \
    xdg-desktop-portal-gtk or xdg-desktop-portal-kde, then try again.";

/// Ask the user for a song (a file ending with one of `extensions`), in a dialog that
/// belongs to the window `owner` (its raw id, where that helps). `None`: they didn't pick
/// one.
///
/// # Errors
///
/// When there's no dialog to show, why, in a sentence or two for the user (the details
/// go to stderr).
pub fn open(owner: Option<u64>, extensions: &[&str]) -> Result<Option<PathBuf>, String> {
    // Tests drive the real app; never let them open a window.
    if cfg!(test) {
        return Ok(None);
    }
    system::open(owner, extensions)
}

#[cfg(windows)]
mod system {
    use super::TITLE;
    use std::path::PathBuf;
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, PCWSTR};

    pub fn open(owner: Option<u64>, extensions: &[&str]) -> Result<Option<PathBuf>, String> {
        // SAFETY: COM is ended below only if it was started here; the strings outlive the
        // calls that use them, and the dialog's answer is freed after it's copied.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let picked = (|| -> windows::core::Result<Option<PathBuf>> {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                let name = HSTRING::from("Songs");
                let spec: Vec<String> = extensions.iter().map(|e| format!("*.{e}")).collect();
                let spec = HSTRING::from(spec.join(";"));
                let filters = [COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(spec.as_ptr()),
                }];
                dialog.SetFileTypes(&filters)?;
                dialog.SetTitle(&HSTRING::from(TITLE))?;
                let options = dialog.GetOptions()?;
                dialog.SetOptions(options | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
                let owner = owner.map(|raw| HWND(raw as usize as *mut _));
                if let Err(e) = dialog.Show(owner) {
                    return if e.code() == ERROR_CANCELLED.to_hresult() {
                        Ok(None)
                    } else {
                        Err(e)
                    };
                }
                let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let picked = path.to_string();
                CoTaskMemFree(Some(path.0 as *const _));
                Ok(picked.ok().map(PathBuf::from))
            })();
            if com.is_ok() {
                CoUninitialize();
            }
            picked.map_err(|e| {
                eprintln!("undavi: the Open dialog failed: {e}");
                format!("Windows couldn't show its Open dialog: {}", e.message())
            })
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::{NO_CHOOSER, TITLE};
    use dbus::arg::{PropMap, RefArg, Variant};
    use dbus::blocking::Connection;
    use dbus::message::MatchRule;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    /// What the portal answers: 0 for a pick, then what was picked.
    type Answer = Arc<Mutex<Option<(u32, PropMap)>>>;

    pub fn open(_owner: Option<u64>, extensions: &[&str]) -> Result<Option<PathBuf>, String> {
        let no_portal = |e: dbus::Error| {
            eprintln!("undavi: no file chooser: {e}");
            NO_CHOOSER.to_string()
        };
        let conn = Connection::new_session().map_err(no_portal)?;
        // The portal answers on a path made of who asks and this token; listen there
        // before asking.
        let token = format!("undavi{}", std::process::id());
        let sender = conn.unique_name().trim_start_matches(':').replace('.', "_");
        let request = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let answer: Answer = Answer::default();
        let rule =
            MatchRule::new_signal("org.freedesktop.portal.Request", "Response").with_path(request);
        let heard = answer.clone();
        conn.add_match(rule, move |(code, results): (u32, PropMap), _, _| {
            *heard.lock().unwrap_or_else(PoisonError::into_inner) = Some((code, results));
            true
        })
        .map_err(no_portal)?;

        // Both cases: file names' cases are their own here.
        let globs: Vec<(u32, String)> = (extensions.iter())
            .flat_map(|e| [format!("*.{e}"), format!("*.{}", e.to_uppercase())])
            .map(|g| (0, g))
            .collect();
        let filter = ("Songs".to_string(), globs);
        let mut options = PropMap::new();
        options.insert("handle_token".into(), Variant(Box::new(token)));
        options.insert("modal".into(), Variant(Box::new(true)));
        options.insert("filters".into(), Variant(Box::new(vec![filter.clone()])));
        options.insert("current_filter".into(), Variant(Box::new(filter)));
        let portal = conn.with_proxy(
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            Duration::from_secs(10),
        );
        let _: (dbus::Path<'static>,) = portal
            .method_call(
                "org.freedesktop.portal.FileChooser",
                "OpenFile",
                ("", TITLE, options),
            )
            .map_err(no_portal)?;
        let (code, results) = loop {
            conn.process(Duration::from_millis(250))
                .map_err(|e| e.to_string())?;
            if let Some(answered) = answer.lock().unwrap_or_else(PoisonError::into_inner).take() {
                break answered;
            }
        };
        // 1: they closed it; anything else, the portal couldn't show one.
        match code {
            0 => {}
            1 => return Ok(None),
            code => {
                eprintln!("undavi: the file chooser failed (it answered {code})");
                return Err(NO_CHOOSER.into());
            }
        }
        let uri = (results.get("uris"))
            .and_then(|v| v.0.as_iter())
            .and_then(|mut uris| uris.next().and_then(|u| u.as_str().map(str::to_string)));
        Ok(uri.and_then(|u| crate::art::file_path(&u)))
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    use std::path::PathBuf;

    pub fn open(_owner: Option<u64>, _extensions: &[&str]) -> Result<Option<PathBuf>, String> {
        Err("there's no file chooser here yet".into())
    }
}
