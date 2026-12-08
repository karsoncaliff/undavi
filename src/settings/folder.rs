//! The presets folder: each of the user's presets and preset groups in a file of its
//! own, so they can be shared. A preset is `<section>/<name>.usp`, a group
//! `groups/<name>.ugp`; the name of the file is the name in the menu. A file someone
//! sends can go anywhere in the folder, in folders of its own too (up to 8 deep): what
//! it is, is in it.
//!
//! A preset file is JSON, with its section in it. A group file is a zip with the group
//! in it ([`GROUP_ENTRY`]). One that's shared has the user's shaders it names in it too
//! (a preset's in its JSON, a group's as `shaders/<name>.wgsl`), and a group's the
//! user's presets in it (`<section>/<name>.usp`); those are taken out into files of their
//! own (the shaders into the shaders folder next to this one) when it's put in the folder
//! (see `share`).
//!
//! [`Folder`] keeps the files in step with the presets in memory: it writes what
//! changed, deletes the files of presets that are gone (only files it read or wrote),
//! and notices files that were added, changed or deleted by hand.

use super::presets::{Found, GroupEntry, Partial, Preset, PresetGroup, SectionId, Sections, Song};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// The format of the files (each says which it's in).
pub const VERSION: u32 = 1;

/// What a preset's file ends with: an Undavi section preset.
pub const PRESET_EXT: &str = "usp";
/// What a group's file ends with: an Undavi group preset.
pub const GROUP_EXT: &str = "ugp";
/// Where the group is in a group's file.
pub const GROUP_ENTRY: &str = "group.json";

/// The folder the groups go in.
pub(super) const GROUPS: &str = "groups";

/// The biggest group file that's read (presets are small), and the most that's read
/// from one: a file in it, and everything.
pub(super) const MAX_GROUP: u64 = 32 << 20;
const MAX_ENTRY: usize = 1 << 20;
const MAX_ALL: usize = 64 << 20;

/// How often the folder is looked at for changes made by hand.
const RESCAN: Duration = Duration::from_secs(1);

/// A preset's file.
#[derive(Serialize, Deserialize)]
struct PresetFile {
    #[serde(default = "first")]
    version: u32,
    /// Which section's it is.
    section: SectionId,
    /// Whether it holds every setting of the section (what the shader values and
    /// shortcuts leave out is at the default), not only those in `settings`.
    #[serde(default, skip_serializing_if = "is_false")]
    complete: bool,
    settings: Partial,
    /// The songs it's for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    songs: Vec<Song>,
    /// The user's shaders it names, by name, with their code (when it's shared).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    shaders: Shaders,
}

/// Shaders by name (without `.wgsl`), with their code: what a shared preset brings.
pub type Shaders = BTreeMap<String, String>;

/// The group in a group's file.
#[derive(Serialize, Deserialize)]
struct GroupFile {
    #[serde(default = "first")]
    version: u32,
    /// Each section's preset, by name, and what the group changes on top of it.
    presets: BTreeMap<SectionId, GroupEntry>,
    /// The songs it's for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    songs: Vec<Song>,
}

fn first() -> u32 {
    1
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// `presets` next to the settings file.
pub fn dir() -> Option<PathBuf> {
    super::config_path().and_then(|p| Some(p.parent()?.join("presets")))
}

/// The shaders folder next to the presets folder `dir`.
pub(super) fn shaders_dir(dir: &Path) -> PathBuf {
    dir.parent().unwrap_or(dir).join("shaders")
}

/// The preset and group files in `dir` and the folders in it, with when each changed.
fn scan(dir: &Path) -> BTreeMap<PathBuf, Option<SystemTime>> {
    crate::folders::files(dir, &[PRESET_EXT, GROUP_EXT])
}

/// Whether `path` ends with `.<ext>`, whatever the case.
pub(crate) fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// A file's name without what it ends with: the name of its preset or group.
pub(super) fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The JSON in a file's text. (Notepad starts what it saves with a byte-order mark.)
fn json_of(text: &str) -> Result<serde_json::Value, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// The preset in a preset file's text (`name` is the file's, and `path` where it is),
/// and the shaders it brings.
pub(super) fn parse_preset(
    text: &str,
    name: String,
    path: &Path,
) -> Result<(SectionId, Preset, Shaders), String> {
    let json = json_of(text)?;
    if json.get("section").is_none() {
        return Err("it isn't a section preset (it doesn't say which section)".into());
    }
    let f: PresetFile = serde_json::from_value(json).map_err(|e| e.to_string())?;
    let preset = Preset {
        name,
        settings: f.settings,
        complete: f.complete,
        songs: f.songs,
        file: Some(path.to_path_buf()),
    };
    Ok((f.section, preset, f.shaders))
}

/// What's in a group's file: the group (its presets and songs), and the presets and
/// shaders that came with it.
#[derive(Debug, Default)]
pub(super) struct Packed {
    pub entries: BTreeMap<SectionId, GroupEntry>,
    pub songs: Vec<Song>,
    pub presets: Vec<(SectionId, Preset)>,
    pub shaders: Shaders,
}

/// The folders and the name of a file in a zip. Zip tools write `/` between them, and
/// some Windows ones a backslash, whatever system reads it.
fn parts(name: &str) -> Vec<&str> {
    name.split(['/', '\\']).filter(|p| !p.is_empty()).collect()
}

/// Whether a file in a group's zip is read: the group, presets and shaders, but nothing
/// hidden or in a hidden folder (nor in `__MACOSX`, where macOS keeps what Finder knows
/// about files).
fn wanted(name: &str) -> bool {
    let parts = parts(name);
    let hidden = parts.iter().any(|p| p.starts_with('.') || *p == "__MACOSX");
    let file = parts.last().copied().unwrap_or_default();
    let is = |ext| has_ext(Path::new(file), ext);
    !hidden && (file == GROUP_ENTRY || is(PRESET_EXT) || is("wgsl"))
}

/// Read a group's file. Its group is the `group.json` nearest the top (one zipped again
/// in a folder of its own is in that folder).
pub(super) fn unpack(bytes: &[u8]) -> Result<Packed, String> {
    let contents = crate::zip::read(bytes, MAX_ENTRY, MAX_ALL, wanted)?;
    let mut out = Packed::default();
    // The group's text, and how many folders down it was.
    let mut group: Option<(usize, &str)> = None;
    for f in &contents.files {
        let text = std::str::from_utf8(&f.data).map_err(|_| format!("{} isn't text", f.name))?;
        let parts = parts(&f.name);
        let file = parts.last().copied().unwrap_or_default();
        let name = stem(Path::new(file));
        if file == GROUP_ENTRY {
            if group.is_none_or(|(depth, _)| parts.len() < depth) {
                group = Some((parts.len(), text));
            }
        } else if has_ext(Path::new(file), "wgsl") {
            out.shaders.insert(name, text.to_string());
        } else {
            let (id, preset, shaders) =
                parse_preset(text, name, Path::new("")).map_err(|e| format!("{}: {e}", f.name))?;
            out.presets.push((id, preset));
            out.shaders.extend(shaders);
        }
    }
    let (_, text) = group.ok_or("it isn't a group preset (it has no group in it)")?;
    let g: GroupFile = serde_json::from_value(json_of(text)?).map_err(|e| e.to_string())?;
    out.entries = g.presets;
    out.songs = g.songs;
    Ok(out)
}

/// What's in one of the folder's files.
enum InFile {
    Preset(SectionId, Preset, Shaders),
    Group(Packed),
}

/// What a file holds, if it's a preset or a group.
fn read_file(path: &Path) -> Result<InFile, String> {
    if has_ext(path, GROUP_EXT) {
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        if size > MAX_GROUP {
            return Err("it's too big to be a group preset".into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        unpack(&bytes).map(InFile::Group)
    } else {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let (id, p, shaders) = parse_preset(&text, stem(path), path)?;
        Ok(InFile::Preset(id, p, shaders))
    }
}

/// Every preset and group in the folder. Files that aren't one are left alone (and
/// said so on stderr). One that was shared (with shaders in it, or a group's with
/// presets) has those taken out into files of their own, and then holds only its preset
/// or group.
pub fn read(dir: &Path) -> Vec<Found> {
    let mut presets: Vec<(SectionId, Preset)> = Vec::new();
    let mut groups: Vec<(PathBuf, Packed)> = Vec::new();
    for path in scan(dir).into_keys() {
        match read_file(&path) {
            Ok(InFile::Preset(id, mut p, shaders)) => {
                if !shaders.is_empty()
                    && let Err(e) = super::share::settle_preset(dir, id, &mut p, shaders)
                {
                    eprintln!(
                        "undavi: couldn't take the shaders out of {}: {e}",
                        path.display()
                    );
                }
                presets.push((id, p));
            }
            Ok(InFile::Group(packed)) => groups.push((path, packed)),
            Err(e) => eprintln!("undavi: skipping {}: {e}", path.display()),
        }
    }
    let mut out = Vec::new();
    for (path, mut packed) in groups {
        if !(packed.presets.is_empty() && packed.shaders.is_empty())
            && let Err(e) = super::share::settle(dir, &path, &mut packed, &mut presets)
        {
            eprintln!(
                "undavi: couldn't take the presets out of {}: {e}",
                path.display()
            );
        }
        out.push(Found::Group {
            name: stem(&path),
            presets: packed.entries,
            songs: packed.songs,
            file: path,
        });
    }
    let presets = presets.into_iter().map(|(id, p)| Found::Preset(id, p));
    presets.chain(out).collect()
}

/// A preset's file.
pub(super) fn preset_text(section: SectionId, p: &Preset) -> String {
    shared_preset_text(section, p, Shaders::new())
}

/// A preset's file, with `shaders` in it.
pub(super) fn shared_preset_text(section: SectionId, p: &Preset, shaders: Shaders) -> String {
    let file = PresetFile {
        version: VERSION,
        section,
        complete: p.complete,
        settings: p.settings.clone(),
        songs: p.songs.clone(),
        shaders,
    };
    serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

/// A group, as its file has it.
pub(super) fn group_text(sections: &Sections, g: &PresetGroup) -> String {
    entries_text(sections.group_entries(g), g.songs.clone())
}

/// A group with these presets and songs, as its file has it.
pub(super) fn entries_text(presets: BTreeMap<SectionId, GroupEntry>, songs: Vec<Song>) -> String {
    let file = GroupFile {
        version: VERSION,
        presets,
        songs,
    };
    serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

/// A group's file: a zip of the group (`text`), and `presets` (name, text) and
/// `shaders` (as `shaders/<name>.wgsl`) with it.
pub(super) fn group_zip(
    text: &str,
    presets: Vec<(String, String)>,
    shaders: Shaders,
) -> Result<Vec<u8>, String> {
    let group = crate::zip::File {
        name: GROUP_ENTRY.into(),
        data: text.as_bytes().to_vec(),
    };
    let shaders = shaders
        .into_iter()
        .map(|(name, code)| (format!("shaders/{name}.wgsl"), code));
    let others = presets
        .into_iter()
        .chain(shaders)
        .map(|(name, text)| crate::zip::File {
            name,
            data: text.into_bytes(),
        });
    let files: Vec<crate::zip::File> = std::iter::once(group).chain(others).collect();
    crate::zip::write(&files, SystemTime::now())
}

/// Write a preset's or group's file (`text` is what it holds: a group's goes in a zip),
/// through a temporary one, so a crash can't leave half of it.
pub(super) fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let bytes = if has_ext(path, GROUP_EXT) {
        group_zip(text, Vec::new(), Shaders::new()).map_err(std::io::Error::other)?
    } else {
        text.as_bytes().to_vec()
    };
    super::write_atomic(path, &bytes)
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// The presets folder, kept in step with the presets.
#[derive(Debug, Default)]
pub struct Folder {
    /// `None`: presets stay in the settings file (in tests, say).
    dir: Option<PathBuf>,
    /// What each file of ours holds, as last read or written.
    written: BTreeMap<PathBuf, String>,
    /// Every file in the folder, and when it changed, as last seen.
    seen: BTreeMap<PathBuf, Option<SystemTime>>,
    /// When the folder was last looked at.
    checked: Option<Instant>,
}

impl Folder {
    /// The folder at `dir`, where the presets in `sections` were read from.
    pub fn new(dir: Option<PathBuf>, sections: &Sections) -> Self {
        let mut folder = Self {
            dir,
            ..Self::default()
        };
        folder.track(sections);
        folder
    }

    /// Where it is (`None`: presets stay in the settings file).
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Take the files of `sections` as they are now as ours.
    pub fn track(&mut self, sections: &Sections) {
        self.written.clear();
        for id in SectionId::ALL {
            for p in sections.get(id).presets() {
                if let Some(file) = &p.file {
                    self.written.insert(file.clone(), preset_text(id, p));
                }
            }
        }
        for g in &sections.groups {
            if let Some(file) = &g.file {
                self.written.insert(file.clone(), group_text(sections, g));
            }
        }
        self.seen = self.dir.as_deref().map(scan).unwrap_or_default();
    }

    /// Every preset and group in the folder.
    pub fn read(&self) -> Vec<Found> {
        self.dir.as_deref().map(read).unwrap_or_default()
    }

    /// Whether files were added, changed or deleted since the folder was last read or
    /// written (looked at once a second at most).
    pub fn changed(&mut self, now: Instant) -> bool {
        let Some(dir) = &self.dir else {
            return false;
        };
        if self.checked.is_some_and(|t| now.duration_since(t) < RESCAN) {
            return false;
        }
        self.checked = Some(now);
        scan(dir) != self.seen
    }

    /// Write the presets and groups that changed into their files (a renamed one to
    /// its new name), and delete the files of those that are gone. Each preset and
    /// group then knows its file; one that couldn't be written has none, and stays in
    /// the settings file.
    pub fn sync(&mut self, sections: &mut Sections) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        let mut wanted: BTreeMap<PathBuf, String> = BTreeMap::new();
        let mut taken: Vec<String> = Vec::new();
        for id in SectionId::ALL {
            let home = dir.join(id.id());
            for i in 0..sections.get(id).presets().len() {
                let p = &sections.get(id).presets()[i];
                let (path, name) =
                    self.place(p.file.as_deref(), &home, &p.name, PRESET_EXT, &mut taken);
                let text = preset_text(id, p);
                let ok = self.put(&path, &text, p.file.as_deref());
                if ok {
                    wanted.insert(path.clone(), text);
                }
                let p = &mut sections.get_mut(id).presets_mut()[i];
                p.file = ok.then_some(path);
                p.name = name;
            }
        }
        let home = dir.join(GROUPS);
        for i in 0..sections.groups.len() {
            let g = &sections.groups[i];
            let (path, name) = self.place(g.file.as_deref(), &home, &g.name, GROUP_EXT, &mut taken);
            let text = group_text(sections, g);
            let ok = self.put(&path, &text, g.file.as_deref());
            if ok {
                wanted.insert(path.clone(), text);
            }
            let g = &mut sections.groups[i];
            g.file = ok.then_some(path);
            g.name = name;
        }
        // The files of what's gone (or was renamed). A name that only changed case is
        // the same file on Windows and macOS: it was moved.
        let keep: Vec<String> = wanted.keys().map(|p| lower(p)).collect();
        for old in self.written.keys().filter(|old| !wanted.contains_key(*old)) {
            if !keep.contains(&lower(old))
                && let Err(e) = std::fs::remove_file(old)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("undavi: couldn't delete {}: {e}", old.display());
            }
            self.seen.remove(old);
        }
        // What was written is seen as it is now; anything else that changed in the
        // meantime is still news for `changed`.
        for path in wanted.keys() {
            if self.written.get(path) != wanted.get(path) {
                let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
                self.seen.insert(path.clone(), modified);
            }
        }
        self.written = wanted;
    }

    /// Where a file goes: where it was, under its (new) name, or in `home`, and the
    /// name it then has (the file ends with `.<ext>`). A name another file has (one
    /// that isn't ours) gets a number after it, so nothing of anyone else's is written
    /// over.
    fn place(
        &self,
        was: Option<&Path>,
        home: &Path,
        name: &str,
        ext: &str,
        taken: &mut Vec<String>,
    ) -> (PathBuf, String) {
        let folder = was.and_then(Path::parent).unwrap_or(home);
        let free = |folder: &Path, name: &str| {
            let at = folder.join(format!("{name}.{ext}"));
            let ours =
                self.written.contains_key(&at) || was.is_some_and(|w| lower(w) == lower(&at));
            !taken.contains(&lower(&at)) && (ours || !at.exists())
        };
        let folder = if free(folder, name) { folder } else { home };
        let name = crate::folders::numbered(name, " ", |n| free(folder, n));
        let at = folder.join(format!("{name}.{ext}"));
        taken.push(lower(&at));
        (at, name)
    }

    /// Write one file, unless it already holds `text` (as far as we know: one deleted
    /// by hand isn't written back, it's read as gone). Returns whether it holds it.
    /// (`text` is what it holds: a group's file is a zip of it.)
    fn put(&self, path: &Path, text: &str, was: Option<&Path>) -> bool {
        if self.written.get(path).is_some_and(|t| t == text) {
            return true;
        }
        // Renamed in case only: move it first (on Windows, writing the new name
        // would keep the old one).
        if let Some(was) = was
            && was != path
            && lower(was) == lower(path)
        {
            let _ = std::fs::rename(was, path);
        }
        match write(path, text) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("undavi: couldn't save {}: {e}", path.display());
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{SectionPresets, ShaderValues};

    fn as_is(_: &str, values: &ShaderValues) -> ShaderValues {
        values.clone()
    }

    #[test]
    fn the_songs_a_preset_or_group_is_for_are_in_its_file() {
        let song = Song::new("Somewhere, slowly", "Luna Bay", "Moon / Tide");
        let mine = Preset {
            name: "Mine".into(),
            songs: vec![song.clone()],
            ..Preset::default()
        };
        let text = preset_text(SectionId::Sound, &mine);
        let (_, back, _) = parse_preset(&text, "Mine".into(), Path::new("")).unwrap();
        assert_eq!(back.songs, std::slice::from_ref(&song));
        // One that's for no song says nothing about songs.
        assert!(!preset_text(SectionId::Sound, &Preset::default()).contains("songs"));
        let group = entries_text(BTreeMap::new(), vec![song.clone()]);
        let zip = group_zip(&group, Vec::new(), Shaders::new()).unwrap();
        assert_eq!(unpack(&zip).unwrap().songs, [song]);
        assert!(!entries_text(BTreeMap::new(), Vec::new()).contains("songs"));
    }

    /// A scratch folder (never the user's).
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("undavi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// The group in a group's file (a zip).
    fn group_in(path: &Path) -> String {
        let bytes = std::fs::read(path).unwrap();
        let contents = crate::zip::read(&bytes, 1 << 20, 1 << 20, |_| true).unwrap();
        let names: Vec<&str> = contents.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, [GROUP_ENTRY], "only the group");
        String::from_utf8(contents.files[0].data.clone()).unwrap()
    }

    fn files(dir: &Path) -> Vec<String> {
        let names = scan(dir).into_keys().map(|p| {
            let p = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
            p.replace(std::path::MAIN_SEPARATOR, "/")
        });
        names.collect()
    }

    #[test]
    fn presets_and_groups_are_files() {
        let dir = scratch("presets");
        let mut s = Sections::default();
        s.settle(&as_is);
        s.sound.sensitivity = 10;
        s.sound.save_new();
        s.sound.rename(0, "Night drive");
        s.sound.finish_rename(0);
        s.new_group(&[SectionId::Sound], &as_is);
        let mut folder = Folder::new(Some(dir.clone()), &s);
        folder.sync(&mut s);
        assert_eq!(files(&dir), ["groups/Group 1.ugp", "sound/Night drive.usp"]);
        assert!(
            !folder.changed(Instant::now()),
            "its own writes aren't changes"
        );

        // Read back, they're the same.
        let mut back = Sections::default();
        back.take_files(read(&dir));
        assert_eq!(back.sound.presets, s.sound.presets);
        assert_eq!(back.groups, s.groups);
        let text = group_in(&dir.join("groups/Group 1.ugp"));
        assert!(text.contains(r#""yours": "Night drive""#), "{text}");

        // Renamed: the file is too, and the group still points to it.
        s.sound.rename(0, "Late");
        s.sound.finish_rename(0);
        folder.sync(&mut s);
        assert_eq!(files(&dir), ["groups/Group 1.ugp", "sound/Late.usp"]);
        let text = group_in(&dir.join("groups/Group 1.ugp"));
        assert!(text.contains(r#""yours": "Late""#), "{text}");
        // Only in case, too (one file where names don't tell cases apart).
        s.sound.rename(0, "LATE");
        folder.sync(&mut s);
        assert_eq!(files(&dir), ["groups/Group 1.ugp", "sound/LATE.usp"]);

        // Deleted: so is its file, and the group's goes with it. What isn't ours
        // stays.
        std::fs::write(dir.join("notes.usp"), "{}").unwrap();
        s.remove_preset(SectionId::Sound, 0);
        s.remove_group(0);
        folder.sync(&mut s);
        assert_eq!(files(&dir), ["notes.usp"]);
        assert_eq!(read(&dir), Vec::new(), "not a preset");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_added_or_changed_by_hand_are_noticed() {
        let dir = scratch("by-hand");
        let mut s = Sections::default();
        s.settle(&as_is);
        let mut folder = Folder::new(Some(dir.clone()), &s);
        let now = Instant::now();
        assert!(!folder.changed(now));
        // Someone sends a preset; it can go anywhere in the folder.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Loud.usp"),
            r#"{"version": 1, "section": "sound", "settings": {"sensitivity": 90}}"#,
        )
        .unwrap();
        assert!(!folder.changed(now), "once a second at most");
        assert!(folder.changed(now + RESCAN));
        s.reload(folder.read());
        folder.track(&s);
        assert_eq!(s.sound.yours(), ["Loud"]);
        assert!(!s.sound.presets[0].complete);
        assert!(s.sound.select(&crate::settings::PresetId::Yours(0), &as_is));
        assert_eq!(s.sound.sensitivity, 90);
        // Writing doesn't move it.
        folder.sync(&mut s);
        assert_eq!(files(&dir), ["Loud.usp"]);
        assert!(!folder.changed(now + RESCAN * 2));
        // Deleted by hand: gone.
        std::fs::remove_file(dir.join("Loud.usp")).unwrap();
        assert!(folder.changed(now + RESCAN * 3));
        s.reload(folder.read());
        assert!(s.sound.yours().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_can_be_sorted_into_folders() {
        let dir = scratch("sorted");
        let mut s = Sections::default();
        s.settle(&as_is);
        let mut folder = Folder::new(Some(dir.clone()), &s);
        let deep = dir.join("colors/catppuccin/dark/Mocha.usp");
        std::fs::create_dir_all(deep.parent().unwrap()).unwrap();
        std::fs::write(&deep, r#"{"section": "colors", "settings": {}}"#).unwrap();
        assert!(folder.changed(Instant::now()));
        s.reload(folder.read());
        folder.track(&s);
        assert_eq!(s.colors.yours(), ["Mocha"]);
        // Renamed, it stays in its folder.
        s.colors.rename(0, "Mocha at night");
        s.colors.finish_rename(0);
        folder.sync(&mut s);
        assert_eq!(files(&dir), ["colors/catppuccin/dark/Mocha at night.usp"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_of_anyone_elses_is_written_over_or_missed() {
        let dir = scratch("others");
        let mut s = Sections::default();
        s.settle(&as_is);
        s.sound.save_new();
        let mut folder = Folder::new(Some(dir.clone()), &s);
        folder.sync(&mut s);
        let now = Instant::now();
        assert!(!folder.changed(now));

        // A file that isn't one of ours has the name: the preset gets another.
        std::fs::write(dir.join("sound/Late.usp"), "my notes").unwrap();
        s.sound.rename(0, "Late");
        s.sound.finish_rename(0);
        folder.sync(&mut s);
        assert_eq!(s.sound.yours(), ["Late 2"]);
        assert_eq!(files(&dir), ["sound/Late 2.usp", "sound/Late.usp"]);
        let notes = std::fs::read_to_string(dir.join("sound/Late.usp")).unwrap();
        assert_eq!(notes, "my notes");

        // A file put there just before a save is still news after it.
        std::fs::write(
            dir.join("sound/Shared.usp"),
            r#"{"section": "sound", "settings": {"spread": 5}}"#,
        )
        .unwrap();
        s.sound.sensitivity = 3;
        assert!(s.sound.save(&as_is));
        folder.sync(&mut s);
        assert!(folder.changed(now + RESCAN));
        s.reload(folder.read());
        assert_eq!(s.sound.yours(), ["Late 2", "Shared"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
