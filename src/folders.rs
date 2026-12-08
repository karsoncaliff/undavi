//! The folders the user keeps files in (shaders, presets): the files in them, in the
//! folders inside them too, so they can be sorted into folders of their own.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// How many folders deep files are looked for.
pub const DEPTH: usize = 8;

/// `name` if `free` says it is, or else the first of `name 2`, `name 3`… that it
/// says is (with `sep` before the number instead of a space): a name for something
/// new that doesn't take another's.
pub fn numbered(name: &str, sep: &str, mut free: impl FnMut(&str) -> bool) -> String {
    if free(name) {
        return name.to_string();
    }
    let mut n: u64 = 2;
    loop {
        let candidate = format!("{name}{sep}{n}");
        if free(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// The files ending with one of `extensions` (`wgsl`, whatever the case) in `dir`,
/// and in the folders in it up to [`DEPTH`] deep, with when each last changed.
/// Hidden files and folders (whose names start with `.`) are left out. Links are
/// followed, and a folder that comes up twice (linked to from inside itself, say)
/// is looked in once.
///
/// This runs every second, so only the files it keeps are looked at more closely
/// than the folder listing does.
pub fn files(dir: &Path, extensions: &[&str]) -> BTreeMap<PathBuf, Option<SystemTime>> {
    let mut out = BTreeMap::new();
    walk(dir, extensions, 0, &mut HashSet::new(), &mut out);
    out
}

fn walk(
    dir: &Path,
    extensions: &[&str],
    depth: usize,
    seen: &mut HashSet<PathBuf>,
    out: &mut BTreeMap<PathBuf, Option<SystemTime>>,
) {
    if let Ok(real) = std::fs::canonicalize(dir)
        && !seen.insert(real)
    {
        return;
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        // A link is what it leads to (and a broken one, nothing).
        let link = kind.is_symlink();
        if (link && path.is_dir()) || kind.is_dir() {
            if depth < DEPTH {
                walk(&path, extensions, depth + 1, seen, out);
            }
            continue;
        }
        let wanted = path
            .extension()
            .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !wanted {
            continue;
        }
        let meta = if link {
            std::fs::metadata(&path)
        } else {
            entry.metadata()
        };
        if let Ok(meta) = meta {
            out.insert(path, meta.modified().ok());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_the_first_free_number() {
        let taken = ["Mocha", "Mocha 2", "Mocha 4"];
        let free = |n: &str| !taken.contains(&n);
        assert_eq!(numbered("Latte", " ", free), "Latte");
        assert_eq!(numbered("Mocha", " ", free), "Mocha 3");
        assert_eq!(numbered("glow", "-", |n| n != "glow"), "glow-2");
    }

    #[test]
    fn files_in_folders_are_found_but_not_hidden_or_too_deep_ones() {
        let dir = std::env::temp_dir().join(format!("undavi-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let deepest = (0..DEPTH).fold(dir.clone(), |d, i| d.join(format!("{i}")));
        let put = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        for path in [
            dir.join("top.wgsl"),
            dir.join("effects/glow.WGSL"),
            dir.join("effects/notes.txt"),
            dir.join(".git/hidden.wgsl"),
            dir.join("effects/.hidden.wgsl"),
            deepest.join("deep.wgsl"),
            deepest.join("deeper/too-deep.wgsl"),
        ] {
            put(&path);
        }
        let found: Vec<PathBuf> = files(&dir, &["wgsl"]).into_keys().collect();
        assert_eq!(
            found,
            [
                deepest.join("deep.wgsl"),
                dir.join("effects/glow.WGSL"),
                dir.join("top.wgsl"),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_but_a_folder_is_looked_in_once() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("undavi-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("effects")).unwrap();
        std::fs::write(dir.join("effects/glow.wgsl"), "").unwrap();
        // A link to a file, one back to the folder itself, and a broken one.
        symlink(dir.join("effects/glow.wgsl"), dir.join("linked.wgsl")).unwrap();
        symlink(&dir, dir.join("effects/loop")).unwrap();
        symlink(dir.join("gone.wgsl"), dir.join("broken.wgsl")).unwrap();
        let found: Vec<PathBuf> = files(&dir, &["wgsl"]).into_keys().collect();
        assert_eq!(
            found,
            [dir.join("effects/glow.wgsl"), dir.join("linked.wgsl")]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
