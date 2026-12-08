//! What the About panel shows: version, credits and the licenses of what Undavi bundles.

use iced::widget::image::Handle;
use iced::widget::svg;
use std::path::Path;
use std::sync::LazyLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How Undavi identifies itself to web services (LRCLIB asks apps to name
/// themselves, their version and a homepage): `Undavi/0.9.0 (+https://…)`, with
/// the `repository` from Cargo.toml, or a short description until one is set.
pub fn user_agent() -> String {
    match env!("CARGO_PKG_REPOSITORY") {
        "" => format!("Undavi/{VERSION} (desktop music visualizer)"),
        repo => format!("Undavi/{VERSION} (+{repo})"),
    }
}

/// The "undavi" wordmark (header and About panel), 47 × 10.
///
/// The wave's rounded ends and the top of its hook touch the edge of the file's
/// 47 × 10 canvas and would be cut off flat, so the canvas is widened by one unit
/// on every side.
pub static TITLE: LazyLock<svg::Handle> = LazyLock::new(|| {
    let source = include_str!("../assets/undavi/title.svg");
    let padded = source.replacen(
        r#"width="47" height="10" viewBox="0 0 47 10""#,
        r#"width="49" height="12" viewBox="-1 -1 49 12""#,
        1,
    );
    debug_assert_ne!(
        padded, source,
        "title.svg's canvas changed; update the padding"
    );
    svg::Handle::from_memory(padded.into_bytes())
});
pub const TITLE_ASPECT: f32 = 49.0 / 12.0;

/// The app icon, decoded once.
pub static ICON: LazyLock<Handle> =
    LazyLock::new(|| Handle::from_bytes(&include_bytes!("../assets/icons/png/undavi-128.png")[..]));

/// Someone whose work Undavi relies on at runtime.
pub struct Credit {
    pub title: &'static str,
    pub detail: &'static str,
    /// Link label and address.
    pub link: Option<(&'static str, &'static str)>,
}

pub const CREDITS: &[Credit] = &[
    Credit {
        title: "Lyrics",
        detail: "From LRCLIB, a free, community-made lyrics database. Fetched while a song \
                 plays and never saved.",
        link: Some(("lrclib.net", "https://lrclib.net")),
    },
    Credit {
        title: "Track info and album art",
        detail: if cfg!(windows) {
            "From your music player, through the media controls in Windows."
        } else {
            "From your music player, over MPRIS."
        },
        link: None,
    },
    Credit {
        title: "Open-source libraries",
        detail: "Built with iced, cpal and about 400 other Rust crates. Their licenses \
                 are installed with Undavi as THIRD-PARTY-LICENSES.txt.",
        link: Some((
            "All licenses",
            "https://github.com/karsoncaliff/undavi/blob/main/packaging/THIRD-PARTY-LICENSES.txt",
        )),
    },
];

/// Something Undavi ships whose license has to travel with it.
pub struct License {
    pub name: &'static str,
    /// License and copyright, in one line.
    pub summary: &'static str,
    pub text: &'static str,
    pub link: Option<(&'static str, &'static str)>,
}

/// Undavi's own license: the NOTICE (copyright and the GPL's additional terms)
/// followed by the GNU GPL itself.
const APP_LICENSE: &str = concat!(
    include_str!("../NOTICE"),
    "\n\n",
    include_str!("../LICENSE")
);
/// The license of the simplex noise in `assets/shaders/scene.wgsl`.
const WEBGL_NOISE_LICENSE: &str = "Copyright (C) 2011 Ashima Arts, (C) 2011-2016 Stefan Gustavson

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the \"Software\"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
";

/// Where the source code is (the GPL's offer of source), from Cargo.toml.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Everything Undavi ships under its own license: Undavi itself first, then
/// bundled third-party work.
pub fn licenses() -> Vec<License> {
    let mut out = vec![License {
        name: "Undavi",
        summary: "\u{00A9} 2026 Karson Califf \u{00B7} GNU GPL 3.0 only. Free software, with no warranty.",
        text: APP_LICENSE,
        link: (!REPOSITORY.is_empty()).then_some(("Source code", REPOSITORY)),
    }];
    out.extend([
        License {
            name: "Inter",
            summary: "SIL Open Font License 1.1 \u{00B7} \u{00A9} 2016 The Inter Project Authors",
            text: include_str!("../assets/fonts/OFL-Inter.txt"),
            link: Some(("rsms.me/inter", "https://rsms.me/inter/")),
        },
        License {
            name: "Material Symbols",
            summary: "Apache License 2.0 \u{00B7} From Google. The icons throughout Undavi.",
            text: include_str!("../assets/icons/ui/LICENSE"),
            link: Some(("fonts.google.com", "https://fonts.google.com/icons")),
        },
        License {
            name: "webgl-noise",
            summary: "MIT License \u{00B7} \u{00A9} 2011 Ashima Arts, \u{00A9} 2011\u{2013}2016 Stefan Gustavson. \
                      The simplex noise behind the Liquid background.",
            text: WEBGL_NOISE_LICENSE,
            link: Some(("github.com/stegu/webgl-noise", "https://github.com/stegu/webgl-noise")),
        },
    ]);
    out
}

/// Open `url` (or a folder) in the default browser (or file manager), without waiting
/// for it.
pub fn open_url(url: &str) {
    // Tests drive the real app; never let them launch a browser.
    if cfg!(test) {
        return;
    }
    if let Err(e) = open(url) {
        eprintln!("undavi: couldn't open {url}: {e}");
    }
}

/// Show `file` in the file manager, picked out in its folder (on Linux, the folder),
/// without waiting for it.
pub fn show_file(file: &Path) {
    // Tests drive the real app; never let them open a window.
    if cfg!(test) {
        return;
    }
    let shown = show(file).and_then(|mut child| {
        // Reap it when it exits so it doesn't linger as a zombie.
        std::thread::Builder::new()
            .name("undavi-open".into())
            .spawn(move || child.wait())
            .map(drop)
    });
    if let Err(e) = shown {
        eprintln!("undavi: couldn't show {}: {e}", file.display());
    }
}

#[cfg(windows)]
fn show(file: &Path) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    // Explorer reads `/select,` and the path as one, quoted its own way.
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", file.display()))
        .spawn()
}

#[cfg(target_os = "macos")]
fn show(file: &Path) -> std::io::Result<std::process::Child> {
    std::process::Command::new("open")
        .arg("-R")
        .arg(file)
        .spawn()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn show(file: &Path) -> std::io::Result<std::process::Child> {
    let folder = file.parent().unwrap_or(file);
    std::process::Command::new("xdg-open").arg(folder).spawn()
}

#[cfg(not(windows))]
fn open(url: &str) -> std::io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(opener).arg(url).spawn()?;
    // Reap the launcher when it exits so it doesn't linger as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(windows)]
fn open(url: &str) -> std::io::Result<()> {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};

    let url = HSTRING::from(url);
    // Finding and starting the program can take a moment.
    std::thread::Builder::new()
        .name("undavi-open".into())
        .spawn(move || {
            // SAFETY: the strings outlive the call, and COM (which the shell may need)
            // is only ended if it was started.
            unsafe {
                let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                let result = ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL);
                // It says so with a number up to 32.
                if result.0 as usize <= 32 {
                    let e = std::io::Error::last_os_error();
                    eprintln!("undavi: couldn't open {url}: {e}");
                }
                if com.is_ok() {
                    CoUninitialize();
                }
            }
        })
        .map(drop)
}
