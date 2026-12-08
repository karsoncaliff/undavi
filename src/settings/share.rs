//! Sharing presets. Export puts one of the user's presets in a `.usp` file, or a group
//! in a `.ugp` file with the user's presets in it, each with the user's shaders it names
//! (its style, its effects, a custom warp): one dropped on the window (or put in the
//! presets folder) is added to the presets folder, and its shaders to the shaders
//! folder. A preset says which section it's for, so where it was doesn't matter: it goes
//! into its section's folder.

use super::folder::{self, GROUP_EXT, GROUPS, MAX_GROUP, PRESET_EXT, Packed, Shaders};
use super::presets::{
    GroupEntry, Partial, Preset, PresetGroup, PresetId, PresetName, SectionId, Sections, file_safe,
    shaders_used, tidy_name,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The biggest preset file that's read: they're small.
const MAX_PRESET: u64 = 1 << 20;

/// What a file brought.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// The presets added to the folder.
    pub presets: usize,
    /// The groups added to it.
    pub groups: usize,
    /// The shaders added to the shaders folder.
    pub shaders: usize,
    /// Presets and groups that were already there, the same.
    pub had: usize,
}

/// "a", "a and b", "a, b and c".
fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// "1 preset", "2 presets".
fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

impl Imported {
    /// What it was, for the file called `file`.
    pub fn said(&self, file: &str) -> String {
        let added: Vec<String> = [
            (self.groups, "preset group"),
            (self.presets, "preset"),
            (self.shaders, "shader"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| count(n, what))
        .collect();
        match (added.is_empty(), self.had) {
            (true, _) => format!("You already have what's in {file}."),
            (false, 0) => format!("Added {} from {file}.", listed(&added)),
            (false, had) => format!(
                "Added {} from {file}. You already had the other {}.",
                listed(&added),
                match had {
                    1 => "one".to_string(),
                    n => n.to_string(),
                }
            ),
        }
    }
}

/// Where one named `name` goes in the folder `home` (its file ending with `.<ext>`), and
/// its name then: not one of `taken` (whatever the case), nor that of a file already
/// there.
fn free(home: &Path, name: &str, kind: &str, ext: &str, taken: &[&str]) -> (PathBuf, String) {
    let mut there: Vec<String> = Vec::new();
    loop {
        let names: Vec<&str> = (taken.iter().copied())
            .chain(there.iter().map(String::as_str))
            .collect();
        let name = tidy_name(name, kind, &names);
        let path = home.join(format!("{name}.{ext}"));
        if !path.exists() {
            return (path, name);
        }
        there.push(name);
    }
}

/// Whether `there` is `name`, whatever the case, or `name` with a number after it (the
/// way one that's added is named when its name was taken).
fn same_name(there: &str, name: &str) -> bool {
    let (there, name) = (there.to_lowercase(), name.to_lowercase());
    there == name
        || (there.strip_prefix(&name))
            .and_then(|rest| rest.strip_prefix(' '))
            .is_some_and(|n| n.parse::<u32>().is_ok_and(|n| n >= 2))
}

/// What each preset that was added is called now, by its section and the name it came
/// with.
type Called = BTreeMap<(SectionId, String), String>;

/// The shaders some of a section's settings (a preset's, or a group's changes) name: its
/// style (`shader`), its effects, those it has settings for (`values`), and what those
/// settings name (a custom warp, say).
fn shader_names(settings: &Partial) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = shaders_used(settings).map(str::to_string).collect();
    if let Some(Value::Object(values)) = settings.get("values") {
        for (shader, its) in values {
            out.insert(shader.clone());
            if let Value::Object(its) = its {
                let named = its.values().filter_map(Value::as_str);
                out.extend(named.map(str::to_string));
            }
        }
    }
    out
}

/// Have settings name the shaders that were renamed (old name to new) by what they're
/// called now, wherever [`shader_names`] finds names. Each name is looked up once, so a
/// new name is never renamed again; and a renamed shader's settings never replace those
/// of one already under its new name.
fn follow_shaders(settings: &mut Partial, renamed: &BTreeMap<String, String>) {
    if renamed.is_empty() {
        return;
    }
    let rename = |v: &mut Value| {
        if let Some(to) = v.as_str().and_then(|name| renamed.get(name)) {
            *v = Value::String(to.clone());
        }
    };
    if let Some(v) = settings.get_mut("shader") {
        rename(v);
    }
    if let Some(Value::Array(effects)) = settings.get_mut("effects") {
        for e in effects {
            if let Some(name) = e.get_mut("name") {
                rename(name);
            }
        }
    }
    if let Some(Value::Object(values)) = settings.get_mut("values") {
        // Those that keep their names first, then the renamed ones where they're free.
        let (moved, kept): (Vec<_>, Vec<_>) = std::mem::take(values)
            .into_iter()
            .partition(|(name, _)| renamed.contains_key(name));
        let moved = moved
            .into_iter()
            .map(|(name, its)| (renamed[&name].clone(), its));
        for (name, mut its) in kept.into_iter().chain(moved) {
            if let Value::Object(its) = &mut its {
                its.values_mut().for_each(rename);
            }
            values.entry(name).or_insert(its);
        }
    }
}

/// The user's shaders that settings name, with their code (`shader` gives one's code by
/// name; the built-in ones have none).
fn carried<'a>(
    settings: impl IntoIterator<Item = &'a Partial>,
    shader: &dyn Fn(&str) -> Option<String>,
) -> Shaders {
    let names: BTreeSet<String> = settings.into_iter().flat_map(shader_names).collect();
    names
        .into_iter()
        .filter_map(|name| Some((name.clone(), shader(&name)?)))
        .collect()
}

/// Whether two shaders' code is the same, whatever the line endings.
fn same_code(a: &str, b: &str) -> bool {
    let tidy = |s: &str| s.replace("\r\n", "\n").trim_end().to_string();
    tidy(a) == tidy(b)
}

/// [`folder::write`], saying which file it couldn't write.
fn put(path: &Path, text: &str) -> Result<(), String> {
    folder::write(path, text).map_err(|e| format!("couldn't write {}: {e}", path.display()))
}

/// Put `shaders` into the shaders folder `dir`, each under its name, unless a shader with
/// other code has it (then `<name>-2`, or the next number that's free, and not one of
/// `named`: the names what's brought in uses). One that's there already, the same, isn't
/// written again. Returns what's called something else now (old name to new).
fn add_shaders(
    dir: &Path,
    shaders: Shaders,
    named: &BTreeSet<String>,
    done: &mut Imported,
) -> Result<BTreeMap<String, String>, String> {
    let mut renamed = BTreeMap::new();
    if shaders.is_empty() {
        return Ok(renamed);
    }
    // What's there (in any folder in it), by name.
    let mut there: Vec<(String, PathBuf)> = crate::folders::files(dir, &["wgsl"])
        .into_keys()
        .map(|p| (folder::stem(&p).to_lowercase(), p))
        .collect();
    for (name, code) in shaders {
        let base = file_safe(&name);
        if base.is_empty() {
            continue;
        }
        // The first name that no shader has, or that this one has already.
        let mut has_it = false;
        let called = crate::folders::numbered(&base, "-", |candidate| {
            if (candidate != base && named.contains(candidate))
                || crate::shaders::builtin(candidate).is_some()
            {
                return false;
            }
            let lower = candidate.to_lowercase();
            let mut files = (there.iter()).filter(|(s, _)| *s == lower).peekable();
            if files.peek().is_none() {
                return true;
            }
            has_it = files
                .filter_map(|(_, p)| std::fs::read_to_string(p).ok())
                .any(|there| same_code(&there, &code));
            has_it
        });
        if !has_it {
            let file = dir.join(format!("{called}.wgsl"));
            put(&file, &code)?;
            there.push((called.to_lowercase(), file));
            done.shaders += 1;
        }
        if called != name {
            renamed.insert(name, called);
        }
    }
    Ok(renamed)
}

/// Put `shaders` into the shaders folder next to the presets folder `dir` (see
/// [`add_shaders`]), and have `settings` name them by what they're called there.
fn bring_shaders(
    dir: &Path,
    settings: &mut Partial,
    shaders: Shaders,
    done: &mut Imported,
) -> Result<(), String> {
    let named = shader_names(settings);
    let renamed = add_shaders(&folder::shaders_dir(dir), shaders, &named, done)?;
    follow_shaders(settings, &renamed);
    Ok(())
}

/// Put `presets` into their sections' folders in `dir`, next to those it has (`have`,
/// which they join, with their files). One that's already there, with its name (or
/// that with a number after it) and settings, isn't put in again; one whose name is
/// taken gets a number after it.
fn add_presets(
    dir: &Path,
    presets: Vec<(SectionId, Preset)>,
    have: &mut Vec<(SectionId, Preset)>,
    done: &mut Imported,
) -> Result<Called, String> {
    let mut called = Called::new();
    for (id, mut p) in presets {
        let came_as = p.name.clone();
        let same = |(i, q): &&(SectionId, Preset)| {
            *i == id
                && same_name(&q.name, &p.name)
                && q.settings == p.settings
                && q.complete == p.complete
                && q.songs == p.songs
        };
        if let Some((_, there)) = have.iter().find(same) {
            called
                .entry((id, came_as))
                .or_insert_with(|| there.name.clone());
            done.had += 1;
            continue;
        }
        let taken: Vec<&str> = (have.iter())
            .filter(|(i, _)| *i == id)
            .map(|(_, q)| q.name.as_str())
            .collect();
        let home = dir.join(id.id());
        let (file, name) = free(&home, &p.name, "Preset", PRESET_EXT, &taken);
        put(&file, &folder::preset_text(id, &p))?;
        called.entry((id, came_as)).or_insert_with(|| name.clone());
        p.name = name;
        p.file = Some(file);
        have.push((id, p));
        done.presets += 1;
    }
    Ok(called)
}

/// Point a group's presets to what they're called now.
fn follow(entries: &mut BTreeMap<SectionId, GroupEntry>, called: &Called) {
    for (&id, e) in entries {
        if let PresetName::Yours(n) = &mut e.preset
            && let Some(now) = called.get(&(id, n.clone()))
        {
            n.clone_from(now);
        }
    }
}

/// Bring in a group that was shared: its shaders into the shaders folder, then its
/// presets into the presets folder `dir` (with those it has, `have`), and point the group
/// to what they're called now.
fn add_packed(
    dir: &Path,
    packed: &mut Packed,
    have: &mut Vec<(SectionId, Preset)>,
    done: &mut Imported,
) -> Result<(), String> {
    let shaders = std::mem::take(&mut packed.shaders);
    let named: BTreeSet<String> = (packed.presets.iter().map(|(_, p)| &p.settings))
        .chain(packed.entries.values().map(|e| &e.changes))
        .flat_map(shader_names)
        .collect();
    let renamed = add_shaders(&folder::shaders_dir(dir), shaders, &named, done)?;
    let mut presets = std::mem::take(&mut packed.presets);
    for (_, p) in &mut presets {
        follow_shaders(&mut p.settings, &renamed);
    }
    for e in packed.entries.values_mut() {
        follow_shaders(&mut e.changes, &renamed);
    }
    let called = add_presets(dir, presets, have, done)?;
    follow(&mut packed.entries, &called);
    Ok(())
}

/// A group's file in the presets folder `dir`, at `path`, with presets or shaders in it
/// (one someone shared, put there by hand): those go into files of their own (the
/// presets with those of the folder, `have`), and then it holds only the group.
pub(super) fn settle(
    dir: &Path,
    path: &Path,
    packed: &mut Packed,
    have: &mut Vec<(SectionId, Preset)>,
) -> Result<(), String> {
    add_packed(dir, packed, have, &mut Imported::default())?;
    put(
        path,
        &folder::entries_text(packed.entries.clone(), packed.songs.clone()),
    )
}

/// A preset's file in the presets folder `dir` with shaders in it (one someone shared,
/// put there by hand): they go into the shaders folder, and then it holds only the
/// preset (pointing to what they're called now).
pub(super) fn settle_preset(
    dir: &Path,
    id: SectionId,
    preset: &mut Preset,
    shaders: Shaders,
) -> Result<(), String> {
    bring_shaders(dir, &mut preset.settings, shaders, &mut Imported::default())?;
    match &preset.file {
        Some(path) => put(path, &folder::preset_text(id, preset)),
        None => Ok(()),
    }
}

/// Add the preset (a `.usp` file) or the group and its presets (a `.ugp` file) at `path`
/// to the presets folder `dir`, which has those of `sections`, and the shaders that came
/// with them to the shaders folder next to it. A group is named for its file; one that's
/// already there, the same, isn't added again.
pub fn import(path: &Path, dir: &Path, sections: &Sections) -> Result<Imported, String> {
    let group = folder::has_ext(path, GROUP_EXT);
    if !group && !folder::has_ext(path, PRESET_EXT) {
        return Err("it isn't a preset (.usp) or a preset group (.ugp)".into());
    }
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > if group { MAX_GROUP } else { MAX_PRESET } {
        return Err("it's too big to be a preset".into());
    }
    let mut have: Vec<(SectionId, Preset)> = (SectionId::ALL.iter())
        .flat_map(|&id| {
            sections
                .get(id)
                .presets()
                .iter()
                .map(move |p| (id, p.clone()))
        })
        .collect();
    let mut done = Imported::default();
    let name = folder::stem(path);
    if !group {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let (id, mut preset, shaders) = folder::parse_preset(&text, name, Path::new(""))?;
        bring_shaders(dir, &mut preset.settings, shaders, &mut done)?;
        add_presets(dir, vec![(id, preset)], &mut have, &mut done)?;
        return Ok(done);
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut packed = folder::unpack(&bytes)?;
    add_packed(dir, &mut packed, &mut have, &mut done)?;
    let same = |g: &&PresetGroup| {
        same_name(&g.name, &name)
            && sections.group_entries(g) == packed.entries
            && g.songs == packed.songs
    };
    if sections.groups.iter().any(|g| same(&g)) {
        done.had += 1;
        return Ok(done);
    }
    let taken: Vec<&str> = sections.groups.iter().map(|g| g.name.as_str()).collect();
    let (file, _) = free(&dir.join(GROUPS), &name, "Group", GROUP_EXT, &taken);
    put(&file, &folder::entries_text(packed.entries, packed.songs))?;
    done.groups += 1;
    Ok(done)
}

/// What's exported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    /// One of the user's presets of a section, by its place.
    Preset(SectionId, usize),
    /// A group, by its place, with the presets of the user's in it (the built-in ones
    /// are everyone's).
    Group(usize),
}

/// Put a preset in a `.usp` file, or a group and the user's presets in it in a `.ugp`
/// file, with the user's shaders they name, in the folder `to`, named for it
/// (`Mocha.usp`, or with a number if that's taken). `shader` gives the code of one of the
/// user's shaders by name. Returns the file.
pub fn export(
    sections: &Sections,
    what: Shared,
    to: &Path,
    shader: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, String> {
    let gone = || "it isn't there any more".to_string();
    let (name, ext, bytes) = match what {
        Shared::Preset(id, i) => {
            let p = sections.get(id).presets().get(i).ok_or_else(gone)?;
            let text = folder::shared_preset_text(id, p, carried([&p.settings], shader));
            (p.name.clone(), PRESET_EXT, text.into_bytes())
        }
        Shared::Group(i) => {
            let g = sections.groups.get(i).ok_or_else(gone)?;
            let yours: Vec<(SectionId, &Preset)> = (g.presets.iter())
                .filter_map(|(&id, p)| match p.preset {
                    PresetId::Yours(k) => sections.get(id).presets().get(k).map(|p| (id, p)),
                    PresetId::BuiltIn(_) => None,
                })
                .collect();
            let settings = (yours.iter().map(|(_, p)| &p.settings))
                .chain(g.presets.values().map(|p| &p.changes));
            let shaders = carried(settings, shader);
            // (In folders by section: two sections' presets can share a name.)
            let presets = (yours.iter())
                .map(|&(id, p)| {
                    let name = format!("{}/{}.{PRESET_EXT}", id.id(), p.name);
                    (name, folder::preset_text(id, p))
                })
                .collect();
            let zip = folder::group_zip(&folder::group_text(sections, g), presets, shaders)?;
            (g.name.clone(), GROUP_EXT, zip)
        }
    };
    let name = crate::folders::numbered(&name, " ", |n| !to.join(format!("{n}.{ext}")).exists());
    let file = to.join(format!("{name}.{ext}"));
    super::write_atomic(&file, &bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Found, GroupPreset, SectionPresets, ShaderValues};

    fn as_is(_: &str, values: &ShaderValues) -> ShaderValues {
        values.clone()
    }

    /// A scratch folder (never the user's).
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("undavi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn found(dir: &Path) -> Vec<String> {
        let files = crate::folders::files(dir, &[PRESET_EXT, GROUP_EXT]).into_keys();
        let files = files.map(|p| {
            let p = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
            p.replace(std::path::MAIN_SEPARATOR, "/")
        });
        files.collect()
    }

    /// A group's file as someone would share it.
    fn group_file(path: &Path, group: &str, presets: &[(&str, &str)]) {
        let presets = (presets.iter())
            .map(|(name, text)| ((*name).to_string(), (*text).to_string()))
            .collect();
        std::fs::write(
            path,
            folder::group_zip(group, presets, Shaders::new()).unwrap(),
        )
        .unwrap();
    }

    fn names_in(file: &Path) -> Vec<String> {
        let bytes = std::fs::read(file).unwrap();
        let contents = crate::zip::read(&bytes, 1 << 20, 1 << 20, |_| true).unwrap();
        contents.files.into_iter().map(|f| f.name).collect()
    }

    const LOUD: &str = r#"{"section": "sound", "settings": {"sensitivity": 90}}"#;
    const LOUDER: &str = r#"{"section": "sound", "settings": {"sensitivity": 95}}"#;
    const NIGHT: &str = r#"{"section": "colors", "settings": {"palette": "ember"}}"#;
    const EVENING: &str =
        r#"{"presets": {"sound": {"yours": "Loud"}, "colors": {"built_in": "Ember"}}}"#;

    #[test]
    fn a_preset_goes_into_its_sections_folder() {
        let dir = scratch("import-preset");
        let presets = dir.join("presets");
        let s = Sections::default();
        // Wherever it was, and whatever folder it's dropped from.
        let file = dir.join("Night.usp");
        std::fs::write(&file, NIGHT).unwrap();
        let done = import(&file, &presets, &s).unwrap();
        assert_eq!(done.said("Night.usp"), "Added 1 preset from Night.usp.");
        assert_eq!(found(&presets), ["colors/Night.usp"]);
        let mut s = Sections::default();
        s.take_files(folder::read(&presets));
        assert_eq!(s.colors.yours(), ["Night"]);
        // Again: it's there.
        let again = import(&file, &presets, &s).unwrap();
        assert_eq!(
            again.said("Night.usp"),
            "You already have what's in Night.usp."
        );
        assert_eq!(found(&presets).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_group_comes_with_its_presets() {
        let dir = scratch("import-group");
        let presets = dir.join("presets");
        // The user has a Loud of their own, and a file that isn't a preset where the
        // next name would go.
        let mut s = Sections::default();
        s.settle(&as_is);
        std::fs::create_dir_all(presets.join("sound")).unwrap();
        let theirs = r#"{"section": "sound", "settings": {"spread": 3}}"#;
        std::fs::write(presets.join("sound/Loud.usp"), theirs).unwrap();
        std::fs::write(presets.join("sound/Loud 2.usp"), "my notes").unwrap();
        s.take_files(folder::read(&presets));
        assert_eq!(s.sound.yours(), ["Loud"]);

        let file = dir.join("Evening.ugp");
        group_file(
            &file,
            EVENING,
            &[
                ("sound/Loud.usp", LOUD),
                ("colors/Night.usp", NIGHT),
                ("__MACOSX/._Night.usp", "\0"),
                ("notes.txt", "hello"),
            ],
        );
        let done = import(&file, &presets, &s).unwrap();
        assert_eq!(
            done,
            Imported {
                presets: 2,
                groups: 1,
                shaders: 0,
                had: 0
            }
        );
        assert_eq!(
            done.said("Evening.ugp"),
            "Added 1 preset group and 2 presets from Evening.ugp."
        );
        assert!(
            !dir.join("shaders").exists(),
            "nothing for the shaders folder"
        );
        assert_eq!(
            found(&presets),
            [
                "colors/Night.usp",
                "groups/Evening.ugp",
                "sound/Loud 2.usp",
                "sound/Loud 3.usp",
                "sound/Loud.usp"
            ]
        );
        let notes = std::fs::read_to_string(presets.join("sound/Loud 2.usp")).unwrap();
        assert_eq!(notes, "my notes");
        // In the folder, the group's file holds only the group, pointing to "Loud 3".
        assert_eq!(
            names_in(&presets.join("groups/Evening.ugp")),
            ["group.json"]
        );
        let mut s = Sections::default();
        s.take_files(folder::read(&presets));
        assert_eq!(s.sound.yours(), ["Loud", "Loud 3"]);
        assert_eq!(
            s.groups[0].presets[&SectionId::Sound],
            GroupPreset {
                preset: PresetId::Yours(1),
                changes: Default::default()
            }
        );

        // Again: it's all there already.
        let again = import(&file, &presets, &s).unwrap();
        assert_eq!(again.had, 3);
        assert_eq!(found(&presets).len(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_group_put_in_the_folder_by_hand_has_its_presets_taken_out() {
        let dir = scratch("settle");
        std::fs::create_dir_all(dir.join("sound")).unwrap();
        std::fs::write(dir.join("sound/Loud.usp"), LOUDER).unwrap();
        group_file(
            &dir.join("Evening.ugp"),
            EVENING,
            &[("sound/Loud.usp", LOUD), ("colors/Night.usp", NIGHT)],
        );
        let read = folder::read(&dir);
        assert_eq!(
            found(&dir),
            [
                "Evening.ugp",
                "colors/Night.usp",
                "sound/Loud 2.usp",
                "sound/Loud.usp"
            ]
        );
        assert_eq!(names_in(&dir.join("Evening.ugp")), ["group.json"]);
        let group = read.iter().find_map(|f| match f {
            Found::Group { presets, .. } => Some(presets),
            Found::Preset(..) => None,
        });
        assert_eq!(
            group.unwrap()[&SectionId::Sound].preset,
            PresetName::Yours("Loud 2".into())
        );
        assert_eq!(read.len(), 4);
        // Read again, nothing more comes out of it.
        assert_eq!(folder::read(&dir).len(), 4);
        assert_eq!(found(&dir).len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_group_zipped_again_or_with_backslashes_reads_the_same() {
        // Unzipped into a folder of its own and zipped again, by a tool that writes
        // backslashes; and a group.json further down that isn't the group.
        let file = |name: &str, text: &str| crate::zip::File {
            name: name.into(),
            data: text.as_bytes().to_vec(),
        };
        let files = [
            file("Evening\\sound\\Loud.usp", LOUD),
            file("Evening\\old\\group.json", "{}"),
            file("Evening\\group.json", EVENING),
            file("Evening\\shaders\\glow.wgsl", "// glow"),
        ];
        let zip = crate::zip::write(&files, std::time::SystemTime::now()).unwrap();
        let packed = folder::unpack(&zip).unwrap();
        assert_eq!(
            packed.entries[&SectionId::Sound].preset,
            PresetName::Yours("Loud".into())
        );
        let presets: Vec<&str> = packed
            .presets
            .iter()
            .map(|(_, p)| p.name.as_str())
            .collect();
        assert_eq!(presets, ["Loud"]);
        assert_eq!(packed.shaders.keys().collect::<Vec<_>>(), ["glow"]);
    }

    #[test]
    fn what_isnt_a_preset_says_so() {
        let dir = scratch("import-bad");
        let presets = dir.join("presets");
        let s = Sections::default();
        let bad = |name: &str, bytes: &[u8]| {
            let file = dir.join(name);
            std::fs::write(&file, bytes).unwrap();
            import(&file, &presets, &s).unwrap_err()
        };
        assert!(bad("cover.png", b"png").contains("isn't a preset"));
        assert!(bad("group.ugp", b"hello").contains("isn't a zip"));
        assert!(bad("notes.usp", b"{\"hello\": 1}").contains("doesn't say which section"));
        let file = dir.join("empty.ugp");
        group_file(&file, "{}", &[]);
        assert!(import(&file, &presets, &s).unwrap_err().contains("presets"));
        assert!(!presets.exists(), "nothing written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preset_or_a_group_goes_out_in_a_file_of_its_own() {
        let dir = scratch("export");
        let presets = dir.join("presets");
        let mut s = Sections::default();
        s.settle(&as_is);
        s.sound.sensitivity = 10;
        s.sound.save_new();
        s.new_group(&[SectionId::Sound], &as_is);
        let mut on_disk = folder::Folder::new(Some(presets.clone()), &s);
        on_disk.sync(&mut s);
        // One sorted into a folder by hand, and not in the group.
        let deep = presets.join("colors/catppuccin/Night.usp");
        std::fs::create_dir_all(deep.parent().unwrap()).unwrap();
        std::fs::write(&deep, NIGHT).unwrap();
        s.reload(on_disk.read());

        // A preset: its file.
        let out = dir.join("out");
        let night = export(&s, Shared::Preset(SectionId::Colors, 0), &out, &code).unwrap();
        assert_eq!(night, out.join("Night.usp"));
        let text = std::fs::read_to_string(&night).unwrap();
        assert!(text.contains(r#""section": "colors""#), "{text}");
        let again = export(&s, Shared::Preset(SectionId::Colors, 0), &out, &code);
        assert_eq!(again.unwrap(), out.join("Night 2.usp"));
        // A group: it, and the presets of the user's in it.
        let group = export(&s, Shared::Group(0), &out, &code).unwrap();
        assert_eq!(group, out.join("Group 1.ugp"));
        assert_eq!(names_in(&group), ["group.json", "sound/Preset 1.usp"]);
        assert!(export(&s, Shared::Group(1), &out, &code).is_err());

        // Somewhere else, the group works.
        let elsewhere = dir.join("elsewhere");
        let mut t = Sections::default();
        t.settle(&as_is);
        let done = import(&group, &elsewhere, &t).unwrap();
        assert_eq!((done.presets, done.groups), (1, 1));
        t.take_files(folder::read(&elsewhere));
        assert_eq!(t.sound.presets[0].settings, s.sound.presets[0].settings);
        assert_eq!(
            t.groups[0].presets[&SectionId::Sound].preset,
            PresetId::Yours(0)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    const WAVE: &str =
        "fn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> { return vec4<f32>(1.0); }";
    const MINE: &str =
        "fn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> { return vec4<f32>(0.5); }";
    const SPARKLE: &str = "fn effect(uv: vec2<f32>, t: f32) -> vec4<f32> { return image(uv); }";

    /// The user's shaders, for exporting.
    fn code(name: &str) -> Option<String> {
        match name {
            "mywave" => Some(WAVE.into()),
            "sparkle" => Some(SPARKLE.into()),
            _ => None,
        }
    }

    fn shaders_in(dir: &Path) -> Vec<String> {
        let files = crate::folders::files(dir, &["wgsl"]).into_keys();
        let files = files.map(|p| {
            let p = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
            p.replace(std::path::MAIN_SEPARATOR, "/")
        });
        files.collect()
    }

    /// A visualizer preset of a shader of the user's, with an effect of theirs.
    fn night() -> Sections {
        let mut s = Sections::default();
        s.settle(&as_is);
        let settings = serde_json::from_str(
            r#"{"shader": "mywave", "effects": [{"name": "sparkle", "on": true}],
                "values": {"mywave": {"rings": 3}, "bars": {"glow": true}}}"#,
        )
        .unwrap();
        s.visualizer.presets_mut().push(Preset {
            name: "Night".into(),
            settings,
            complete: false,
            songs: Vec::new(),
            file: None,
        });
        s
    }

    #[test]
    fn what_shaders_settings_name() {
        let settings: Partial = serde_json::from_str(
            r#"{"shader": "album-art", "dim_pct": 30,
                "effects": [{"name": "sparkle", "on": false}],
                "values": {"album-art": {"animation": "wobble", "blur": 3}}}"#,
        )
        .unwrap();
        let names: Vec<String> = shader_names(&settings).into_iter().collect();
        assert_eq!(names, ["album-art", "sparkle", "wobble"]);
        let mut renamed = settings.clone();
        let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(a, b)| ((*a).into(), (*b).into()))
                .collect()
        };
        follow_shaders(
            &mut renamed,
            &map(&[("wobble", "wobble-2"), ("sparkle", "sparkle-2")]),
        );
        let names: Vec<String> = shader_names(&renamed).into_iter().collect();
        assert_eq!(names, ["album-art", "sparkle-2", "wobble-2"]);
        assert_eq!(renamed["dim_pct"], 30);

        // One look-up each: a new name that's another's old one isn't renamed again.
        let mut chained: Partial = serde_json::from_str(
            r#"{"shader": "wave", "effects": [{"name": "wave-2", "on": true}],
                "values": {"wave": {"a": 1}, "wave-2": {"b": 2}}}"#,
        )
        .unwrap();
        follow_shaders(
            &mut chained,
            &map(&[("wave", "wave-3"), ("wave-2", "wave-4")]),
        );
        assert_eq!(chained["shader"], "wave-3");
        assert_eq!(chained["effects"][0]["name"], "wave-4");
        assert_eq!(chained["values"]["wave-3"]["a"], 1);
        assert_eq!(chained["values"]["wave-4"]["b"], 2);
        // And a shader's settings never replace another's.
        let mut taken: Partial =
            serde_json::from_str(r#"{"values": {"a": {"x": 1}, "b": {"y": 2}}}"#).unwrap();
        follow_shaders(&mut taken, &map(&[("a", "b")]));
        assert_eq!(taken["values"]["b"]["y"], 2);
    }

    #[test]
    fn a_preset_brings_the_shaders_it_names() {
        let dir = scratch("shaders");
        let s = night();
        let out = dir.join("out");
        let file = export(&s, Shared::Preset(SectionId::Visualizer, 0), &out, &code).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let carried: Vec<&String> = json["shaders"].as_object().unwrap().keys().collect();
        assert_eq!(carried, ["mywave", "sparkle"], "not the built-in Bars");

        // Somewhere new, they go into the shaders folder.
        let elsewhere = dir.join("elsewhere");
        let presets = elsewhere.join("presets");
        let shaders = elsewhere.join("shaders");
        let mut t = Sections::default();
        t.settle(&as_is);
        let done = import(&file, &presets, &t).unwrap();
        assert_eq!(
            done.said("Night.usp"),
            "Added 1 preset and 2 shaders from Night.usp."
        );
        assert_eq!(shaders_in(&shaders), ["mywave.wgsl", "sparkle.wgsl"]);
        assert_eq!(
            std::fs::read_to_string(shaders.join("mywave.wgsl")).unwrap(),
            WAVE
        );
        let text = std::fs::read_to_string(presets.join("visualizer/Night.usp")).unwrap();
        assert!(
            !text.contains("shaders"),
            "the preset's own file doesn't keep them"
        );
        // Again: all there.
        t.take_files(folder::read(&presets));
        let again = import(&file, &presets, &t).unwrap();
        assert_eq!(
            again.said("Night.usp"),
            "You already have what's in Night.usp."
        );
        assert_eq!(shaders_in(&shaders).len(), 2);

        // Where another shader has the name (and the effect is there, in a folder of
        // its own): it comes in as "mywave-2", and the preset uses that.
        let other = dir.join("other");
        let presets = other.join("presets");
        let shaders = other.join("shaders");
        std::fs::create_dir_all(shaders.join("effects")).unwrap();
        std::fs::write(shaders.join("mywave.wgsl"), MINE).unwrap();
        std::fs::write(
            shaders.join("effects/sparkle.wgsl"),
            SPARKLE.replace('\n', "\r\n"),
        )
        .unwrap();
        let mut t = Sections::default();
        t.settle(&as_is);
        let done = import(&file, &presets, &t).unwrap();
        assert_eq!((done.presets, done.shaders), (1, 1));
        assert_eq!(
            shaders_in(&shaders),
            ["effects/sparkle.wgsl", "mywave-2.wgsl", "mywave.wgsl"]
        );
        assert_eq!(
            std::fs::read_to_string(shaders.join("mywave.wgsl")).unwrap(),
            MINE
        );
        t.take_files(folder::read(&presets));
        let night = &t.visualizer.presets[0].settings;
        let names: Vec<String> = shader_names(night).into_iter().collect();
        assert_eq!(names, ["bars", "mywave-2", "sparkle"]);
        // Again: "mywave-2" is the one.
        let again = import(&file, &presets, &t).unwrap();
        assert_eq!((again.presets, again.shaders, again.had), (0, 0, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shaders_renamed_on_the_way_in_stay_apart() {
        // It brings "wave" and "wave-2"; the user has another "wave".
        let dir = scratch("renames");
        let presets = dir.join("presets");
        let shaders = dir.join("shaders");
        std::fs::create_dir_all(&shaders).unwrap();
        std::fs::write(shaders.join("wave.wgsl"), MINE).unwrap();
        let file = dir.join("Two.usp");
        let shared = serde_json::json!({
            "section": "visualizer",
            "settings": {
                "shader": "wave",
                "effects": [{"name": "wave-2", "on": true}],
                "values": {"wave": {"a": 1}, "wave-2": {"b": 2}}
            },
            "shaders": {"wave": WAVE, "wave-2": SPARKLE}
        });
        std::fs::write(&file, shared.to_string()).unwrap();
        let mut s = Sections::default();
        s.settle(&as_is);
        let done = import(&file, &presets, &s).unwrap();
        assert_eq!((done.presets, done.shaders), (1, 2));
        // "wave" can't be "wave-2", which the preset uses for another shader.
        assert_eq!(
            shaders_in(&shaders),
            ["wave-2.wgsl", "wave-3.wgsl", "wave.wgsl"]
        );
        let code = |name: &str| std::fs::read_to_string(shaders.join(name)).unwrap();
        assert_eq!(
            (code("wave-3.wgsl"), code("wave-2.wgsl")),
            (WAVE.into(), SPARKLE.into())
        );
        let mut s = Sections::default();
        s.take_files(folder::read(&presets));
        let two = &s.visualizer.presets[0].settings;
        assert_eq!(two["shader"], "wave-3");
        assert_eq!(two["effects"][0]["name"], "wave-2");
        assert_eq!(two["values"]["wave-3"]["a"], 1);
        assert_eq!(two["values"]["wave-2"]["b"], 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_group_brings_the_shaders_of_its_presets_and_changes() {
        let dir = scratch("group-shaders");
        let mut s = night();
        // A group of Night, and of Ambient with a warp of the user's.
        s.visualizer.set_selected(Some(PresetId::Yours(0)));
        s.new_group(&[SectionId::Visualizer, SectionId::Background], &as_is);
        let changes = serde_json::from_str(r#"{"values": {"ambient": {"animation": "wobble"}}}"#);
        s.groups[0]
            .presets
            .get_mut(&SectionId::Background)
            .unwrap()
            .changes = changes.unwrap();
        let code = |name: &str| match name {
            "wobble" => Some("fn warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q; }".into()),
            name => code(name),
        };
        let out = dir.join("out");
        let file = export(&s, Shared::Group(0), &out, &code).unwrap();
        assert_eq!(
            names_in(&file),
            [
                "group.json",
                "visualizer/Night.usp",
                "shaders/mywave.wgsl",
                "shaders/sparkle.wgsl",
                "shaders/wobble.wgsl"
            ]
        );

        // Somewhere new, where "wobble" is another warp: it comes in as "wobble-2", and
        // the group's changes use that.
        let elsewhere = dir.join("elsewhere");
        let presets = elsewhere.join("presets");
        let shaders = elsewhere.join("shaders");
        std::fs::create_dir_all(&shaders).unwrap();
        let theirs = "fn warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q * 2.0; }";
        std::fs::write(shaders.join("wobble.wgsl"), theirs).unwrap();
        let mut t = Sections::default();
        t.settle(&as_is);
        let done = import(&file, &presets, &t).unwrap();
        assert_eq!((done.groups, done.presets, done.shaders), (1, 1, 3));
        assert_eq!(
            shaders_in(&shaders),
            [
                "mywave.wgsl",
                "sparkle.wgsl",
                "wobble-2.wgsl",
                "wobble.wgsl"
            ]
        );
        t.take_files(folder::read(&presets));
        let changes = &t.groups[0].presets[&SectionId::Background].changes;
        assert_eq!(changes["values"]["ambient"]["animation"], "wobble-2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preset_put_in_the_folder_with_shaders_gives_them_up() {
        let dir = scratch("settle-shaders");
        let presets = dir.join("presets");
        let s = night();
        let file = export(
            &s,
            Shared::Preset(SectionId::Visualizer, 0),
            &presets,
            &code,
        );
        let file = file.unwrap();
        let read = folder::read(&presets);
        assert_eq!(read.len(), 1);
        assert_eq!(
            shaders_in(&dir.join("shaders")),
            ["mywave.wgsl", "sparkle.wgsl"]
        );
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("shaders"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
