//! Sections and their presets.
//!
//! Each section of the settings window ([`SectionId`]) keeps its settings, the
//! presets saved from them and the preset in use together, as a [`Section`].
//! [`SectionPresets`] is what the preset menu needs from any of them.
//!
//! A preset holds every setting of its section (a built-in one, say), or only some
//! of them: loading it changes what it holds and leaves the rest. Each of the user's
//! presets and groups is a file of its own (see [`super::folder`]); the settings file
//! names them, in their order.

use super::controls::{Action, Shortcuts};
use super::{
    Accent, BackgroundSettings, ColorSettings, ControlSettings, Detail, FrameRate, GeneralSettings,
    LyricsSettings, NowPlayingMode, NowPlayingSettings, Palette, PlaybackSettings, PlaybackStyle,
    ShaderEffect, ShaderValues, TuningSettings, VisualSettings,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// A section of the settings window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionId {
    /// How the bars react to sound ([`TuningSettings`]).
    Sound,
    /// Which visualizer, and its settings ([`VisualSettings`]).
    Visualizer,
    /// The palette and the accent ([`ColorSettings`]).
    Colors,
    /// Which background, its settings and effects ([`BackgroundSettings`]).
    Background,
    /// How the current track is shown ([`NowPlayingSettings`]).
    NowPlaying,
    /// The seek bar and the buttons around it ([`PlaybackSettings`]).
    Playback,
    /// The lyrics ([`LyricsSettings`]).
    Lyrics,
    /// The keyboard and the mouse ([`ControlSettings`]).
    Controls,
    /// Auto-hide, the window and updates ([`GeneralSettings`]).
    General,
}

impl SectionId {
    /// Every section, in the order they're listed.
    pub const ALL: [SectionId; 9] = [
        SectionId::Sound,
        SectionId::Visualizer,
        SectionId::Colors,
        SectionId::Background,
        SectionId::NowPlaying,
        SectionId::Playback,
        SectionId::Lyrics,
        SectionId::Controls,
        SectionId::General,
    ];

    /// What it's called in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            SectionId::Sound => "sound",
            SectionId::Visualizer => "visualizer",
            SectionId::Colors => "colors",
            SectionId::Background => "background",
            SectionId::NowPlaying => "now_playing",
            SectionId::Playback => "playback",
            SectionId::Lyrics => "lyrics",
            SectionId::Controls => "controls",
            SectionId::General => "general",
        }
    }

    /// The name shown in the settings window.
    pub fn name(self) -> &'static str {
        match self {
            SectionId::Sound => "Sound",
            SectionId::Visualizer => "Visualizer",
            SectionId::Colors => "Colors",
            SectionId::Background => "Background",
            SectionId::NowPlaying => "Now playing",
            SectionId::Playback => "Playback bar",
            SectionId::Lyrics => "Lyrics",
            SectionId::Controls => "Controls",
            SectionId::General => "General",
        }
    }
}

/// A preset of some section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetId {
    /// One that comes with Undavi, by its name.
    BuiltIn(String),
    /// One the user saved, by its place in [`Section::presets`].
    Yours(usize),
}

/// A preset by its name, the way files point to one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetName {
    /// One that comes with Undavi.
    BuiltIn(String),
    /// One of the user's.
    Yours(String),
}

/// Some of a section's settings, the way the settings file has them.
pub type Partial = Map<String, Value>;

/// One setting of a section, by where it is in the saved settings: a field
/// (`["sensitivity"]`), or one entry of a field that holds many, like a shader's
/// setting (`["values", "bars", "glow"]`) or a shortcut (`["shortcuts", "play"]`).
pub type Part = Vec<String>;

/// What a preset sets, setting by setting.
type Sets = BTreeMap<Part, Value>;

/// A saved set of one section's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    /// The name the user gave it (at most 40 characters when typed), which is also
    /// its file's.
    pub name: String,
    /// What it holds, the way the settings file has it.
    pub settings: Partial,
    /// Whether it holds every setting of its section, like a built-in one: what its
    /// shader values (or shortcuts) leave out is at the default. Otherwise it holds
    /// only what's in `settings`.
    pub complete: bool,
    /// The songs it's for: it's used while one of them plays.
    pub songs: Vec<Song>,
    /// Its file in the presets folder, once it has one.
    pub file: Option<PathBuf>,
}

/// A song, the way the music player names it, that a preset (or group) is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    /// Its title.
    pub title: String,
    /// Its artists, the way the player joins them.
    #[serde(default)]
    pub artist: String,
    /// Its album.
    #[serde(default)]
    pub album: String,
}

impl Song {
    /// The song with these names, without the spaces around them.
    pub fn new(title: &str, artist: &str, album: &str) -> Self {
        Self {
            title: title.trim().into(),
            artist: artist.trim().into(),
            album: album.trim().into(),
        }
    }

    /// Whether it's the song with these names: the same title, artist and album,
    /// whatever the case and the spaces around them.
    pub fn is(&self, title: &str, artist: &str, album: &str) -> bool {
        let same = |a: &str, b: &str| {
            let lower = |s: &str| {
                s.trim()
                    .chars()
                    .flat_map(char::to_lowercase)
                    .collect::<Vec<_>>()
            };
            lower(a) == lower(b)
        };
        same(&self.title, title) && same(&self.artist, artist) && same(&self.album, album)
    }

    /// Whether it's `other` (see [`Song::is`]).
    pub fn is_song(&self, other: &Song) -> bool {
        self.is(&other.title, &other.artist, &other.album)
    }
}

/// A preset that comes with Undavi.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltIn<T> {
    /// The name shown in the menu.
    pub name: &'static str,
    /// The settings it restores.
    pub settings: T,
}

/// Fills in the settings a shader (by name) declares but the saved values leave
/// out, so two sets of values that look the same also compare the same.
pub type Fill<'a> = &'a dyn Fn(&str, &ShaderValues) -> ShaderValues;

/// The settings of one section.
pub trait SectionSettings: Clone + PartialEq + Default + Serialize + DeserializeOwned {
    /// Fields that presets leave as they are: they're about the window, not the look.
    const LEFT_OUT: &'static [&'static str] = &[];
    /// Fields that hold many settings, and how deep: a shader's values are by
    /// shader, then by setting.
    const SPARSE: &'static [(&'static str, usize)] = &[];

    /// The presets that come with Undavi. The first one is the default settings.
    fn built_in() -> Vec<BuiltIn<Self>>;

    /// Bring every field back into its documented range (used after loading from
    /// disk).
    fn clamped(self) -> Self {
        self
    }

    /// What a preset of everything stores: what's part of the section's look.
    fn for_preset(&self) -> Self {
        self.clone()
    }

    /// `json` (saved settings) with what the sparse fields leave out at the default
    /// filled in: for what's in use, what's there, and the entries in `also`.
    fn filled(json: Partial, _also: &BTreeSet<String>, _fill: Fill<'_>) -> Partial {
        json
    }

    /// Whether these only make sense with a music player connection.
    fn needs_media(&self) -> bool {
        false
    }
}

fn to_map<T: Serialize>(t: &T) -> Partial {
    match serde_json::to_value(t) {
        Ok(Value::Object(map)) => map,
        _ => Partial::new(),
    }
}

/// How deep a sparse field goes; `None` for any other.
fn depth<T: SectionSettings>(field: &str) -> Option<usize> {
    T::SPARSE.iter().find(|(f, _)| *f == field).map(|(_, d)| *d)
}

/// The saved settings of a preset of everything.
fn whole<T: SectionSettings>(settings: &T) -> Partial {
    let mut json = to_map(&settings.for_preset());
    for field in T::LEFT_OUT {
        json.remove(*field);
    }
    json
}

/// Every setting `json` has: its fields, and each entry of the sparse ones.
fn leaves<T: SectionSettings>(json: &Partial) -> Vec<Part> {
    fn entries(v: &Value, at: Part, depth: usize, out: &mut Vec<Part>) {
        if depth == 0 {
            out.push(at);
        } else if let Value::Object(map) = v {
            for (k, v) in map {
                let mut next = at.clone();
                next.push(k.clone());
                entries(v, next, depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for (k, v) in json {
        if T::LEFT_OUT.contains(&k.as_str()) {
            continue;
        }
        match depth::<T>(k) {
            Some(d) => entries(v, vec![k.clone()], d, &mut out),
            None => out.push(vec![k.clone()]),
        }
    }
    out
}

/// The entries of sparse fields that `parts` are in (the shaders, say).
fn entries<'p, T: SectionSettings>(parts: impl IntoIterator<Item = &'p Part>) -> BTreeSet<String> {
    parts
        .into_iter()
        .filter(|p| p.len() > 1 && depth::<T>(&p[0]).is_some())
        .map(|p| p[1].clone())
        .collect()
}

fn get<'a>(json: &'a Partial, part: &[String]) -> Option<&'a Value> {
    let (first, rest) = part.split_first()?;
    rest.iter()
        .try_fold(json.get(first)?, |v, k| v.get(k.as_str()))
}

fn set(json: &mut Partial, part: &[String], value: Value) {
    let Some((last, path)) = part.split_last() else {
        return;
    };
    let mut map = json;
    for k in path {
        let entry = map
            .entry(k.clone())
            .or_insert_with(|| Value::Object(Partial::new()));
        if !entry.is_object() {
            *entry = Value::Object(Partial::new());
        }
        map = entry.as_object_mut().expect("it's an object now");
    }
    map.insert(last.clone(), value);
}

/// Take a setting out, and what's left empty around it.
fn unset(json: &mut Partial, part: &[String]) {
    match part {
        [] => {}
        [last] => {
            json.remove(last);
        }
        [first, rest @ ..] => {
            if let Some(Value::Object(inner)) = json.get_mut(first) {
                unset(inner, rest);
                if inner.is_empty() {
                    json.remove(first);
                }
            }
        }
    }
}

/// What a preset sets: everything `json` has (with the defaults it leaves out, for
/// a preset of everything), or only what's in it.
fn explicit<T: SectionSettings>(json: &Partial, complete: bool, fill: Fill<'_>) -> Sets {
    let json = if complete {
        T::filled(json.clone(), &BTreeSet::new(), fill)
    } else {
        json.clone()
    };
    leaves::<T>(&json)
        .into_iter()
        .filter_map(|p| Some((p.clone(), get(&json, &p)?.clone())))
        .collect()
}

/// Whether `settings` are as `sets` has them.
fn holds<T: SectionSettings>(settings: &T, sets: &Sets, fill: Fill<'_>) -> bool {
    let now = T::filled(to_map(settings), &entries::<T>(sets.keys()), fill);
    sets.iter().all(|(p, v)| get(&now, p) == Some(v))
}

/// `settings`, with what `sets` has. What a sparse field then has at the default is
/// left out, as it is when nothing's been changed.
fn applied<T: SectionSettings>(settings: &T, sets: &Sets, fill: Fill<'_>) -> T {
    let mut json = to_map(settings);
    for (p, v) in sets {
        set(&mut json, p, v.clone());
    }
    let sparse: Vec<Part> = leaves::<T>(&json)
        .into_iter()
        .filter(|p| depth::<T>(&p[0]).is_some())
        .collect();
    let mut bare = json.clone();
    for (field, _) in T::SPARSE {
        bare.remove(*field);
    }
    let defaults = T::filled(bare, &entries::<T>(&sparse), fill);
    for p in &sparse {
        if get(&defaults, p).is_some() && get(&defaults, p) == get(&json, p) {
            unset(&mut json, p);
        }
    }
    match serde_json::from_value::<T>(Value::Object(json)) {
        Ok(t) => t.clamped(),
        Err(_) => settings.clone(),
    }
}

/// Only `parts` of `settings`, the way a preset that holds them has them.
fn pick<T: SectionSettings>(settings: &T, parts: &BTreeSet<Part>, fill: Fill<'_>) -> Partial {
    let now = T::filled(to_map(settings), &entries::<T>(parts), fill);
    let mut out = Partial::new();
    for p in parts {
        if let Some(v) = get(&now, p) {
            set(&mut out, p, v.clone());
        }
    }
    out
}

/// One section: its settings, the presets saved from them, and the one in use.
/// Reads as its settings (`section.sensitivity`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Section<T> {
    /// The current settings.
    pub settings: T,
    /// The user's presets.
    pub presets: Vec<Preset>,
    /// The preset the settings were last loaded from or saved as. `None` until
    /// [`SectionPresets::settle`] has looked for it.
    pub selected: Option<PresetId>,
}

impl<T> std::ops::Deref for Section<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.settings
    }
}

impl<T> std::ops::DerefMut for Section<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.settings
    }
}

impl<T: SectionSettings> Section<T> {
    /// What a preset sets, if it exists.
    fn sets(&self, id: &PresetId, fill: Fill<'_>) -> Option<Sets> {
        match id {
            PresetId::BuiltIn(name) => T::built_in()
                .into_iter()
                .find(|b| b.name == name)
                .map(|b| explicit::<T>(&whole(&b.settings), true, fill)),
            PresetId::Yours(i) => self
                .presets
                .get(*i)
                .map(|p| explicit::<T>(&p.settings, p.complete, fill)),
        }
    }

    fn exists(&self, id: &PresetId) -> bool {
        match id {
            PresetId::BuiltIn(name) => T::built_in().iter().any(|b| b.name == name),
            PresetId::Yours(i) => *i < self.presets.len(),
        }
    }

    fn default_id() -> PresetId {
        let first = T::built_in().first().map_or("", |b| b.name);
        PresetId::BuiltIn(first.into())
    }

    /// Save `settings` as a new preset and use it. Returns its place.
    fn push(&mut self, settings: Partial, complete: bool) -> usize {
        let name = next_name("Preset", &self.yours());
        self.presets.push(Preset {
            name,
            settings,
            complete,
            songs: Vec::new(),
            file: None,
        });
        let i = self.presets.len() - 1;
        self.selected = Some(PresetId::Yours(i));
        i
    }

    /// Bring the settings, and those of every preset of everything, back into range.
    pub fn clamped(mut self) -> Self {
        self.settings = self.settings.clamped();
        for p in self.presets.iter_mut().filter(|p| p.complete) {
            if let Ok(t) = serde_json::from_value::<T>(Value::Object(p.settings.clone())) {
                p.settings = whole(&t.clamped());
            }
        }
        self
    }
}

/// What the preset menu does with a section, whatever its settings are.
pub trait SectionPresets {
    /// The settings, as they're saved.
    fn json(&self) -> Value;
    /// Change some of the settings, by their saved names. Returns whether that made
    /// sense.
    fn set_json(&mut self, fields: &[(&str, Value)]) -> bool;
    /// The names of the presets that come with Undavi, and whether each needs a
    /// music player connection.
    fn built_in(&self) -> Vec<(&'static str, bool)>;
    /// The names of the user's presets.
    fn yours(&self) -> Vec<&str>;
    /// The user's presets.
    fn presets(&self) -> &[Preset];
    /// The same, to change them.
    fn presets_mut(&mut self) -> &mut Vec<Preset>;
    /// The preset in use.
    fn selected(&self) -> PresetId;
    /// Use a preset without loading it (`None`: settle on one).
    fn set_selected(&mut self, id: Option<PresetId>);
    /// Its name.
    fn selected_name(&self) -> String;
    /// Whether the settings differ from it (in what it holds).
    fn edited(&self, fill: Fill<'_>) -> bool;
    /// Make sure the preset in use exists: if it doesn't, pick one the settings
    /// match, or the default one (they're then an edited version of it).
    fn settle(&mut self, fill: Fill<'_>);
    /// Load a preset: what it holds changes, and the rest stays. Returns whether it
    /// exists.
    fn select(&mut self, id: &PresetId, fill: Fill<'_>) -> bool;
    /// Go back to the settings of the preset in use.
    fn discard(&mut self, fill: Fill<'_>);
    /// Overwrite the preset in use with the current settings (what it holds).
    /// Returns whether it could: built-in ones can't be overwritten.
    fn save(&mut self, fill: Fill<'_>) -> bool;
    /// Save every setting as a new preset and use it. Returns its place among the
    /// user's presets.
    fn save_new(&mut self) -> usize;
    /// Save only `parts` as a new preset and use it. Returns its place.
    fn save_picked(&mut self, parts: &BTreeSet<Part>, fill: Fill<'_>) -> usize;
    /// Every setting a preset can hold now.
    fn parts(&self, fill: Fill<'_>) -> BTreeSet<Part>;
    /// The settings that differ from the preset in use (from the defaults, for what
    /// it doesn't hold).
    fn differing(&self, fill: Fill<'_>) -> BTreeSet<Part>;
    /// Only `parts` of the settings, as saved.
    fn pick(&self, parts: &BTreeSet<Part>, fill: Fill<'_>) -> Partial;
    /// Change what `partial` holds to its values.
    fn apply(&mut self, partial: &Partial, fill: Fill<'_>);
    /// Whether the settings are a preset's, with `changes` on top.
    fn holds(&self, id: &PresetId, changes: &Partial, fill: Fill<'_>) -> bool;
    /// Back to the default settings (and the default preset).
    fn reset(&mut self);
    /// Rename one of the user's presets.
    fn rename(&mut self, i: usize, name: &str);
    /// Tidy a name after typing (see [`tidy_name`]).
    fn finish_rename(&mut self, i: usize);
    /// Move one of the user's presets up (-1) or down (+1). Returns its new place.
    fn shift(&mut self, i: usize, delta: isize) -> usize;
    /// Delete one of the user's presets.
    fn remove(&mut self, i: usize);
}

/// How long a typed name gets.
const MAX_NAME: usize = 40;

fn taken(name: &str, taken: &[&str]) -> bool {
    taken
        .iter()
        .any(|t| t.to_lowercase() == name.to_lowercase())
}

/// "Preset N" (or whatever `kind` is) with the first N not already taken.
fn next_name(kind: &str, names: &[&str]) -> String {
    (1..)
        .map(|n| format!("{kind} {n}"))
        .find(|name| !taken(name, names))
        .unwrap_or_default()
}

/// A name a file (or folder) can have anywhere: trimmed, with `-` for what file names
/// can't have, without dots at the end, and not a name Windows keeps for devices. It
/// can be empty.
pub fn file_safe(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let mut clean = clean.trim().trim_end_matches('.').trim_end().to_string();
    let device = |s: &str| {
        let s = s.to_uppercase();
        ["CON", "PRN", "AUX", "NUL"].contains(&s.as_str())
            || ((s.starts_with("COM") || s.starts_with("LPT"))
                && s.len() == 4
                && s.ends_with(|c: char| c.is_ascii_digit()))
    };
    if device(&clean) {
        clean.push('-');
    }
    clean
}

/// A name as it's kept, since it's also a file's: [`file_safe`], never empty (`kind`
/// and a number), and not one of `others`, whatever the case (then with a number
/// after it).
pub fn tidy_name(name: &str, kind: &str, others: &[&str]) -> String {
    let clean = file_safe(name);
    if clean.is_empty() {
        return next_name(kind, others);
    }
    crate::folders::numbered(&clean, " ", |name| !taken(name, others))
}

impl<T: SectionSettings> SectionPresets for Section<T> {
    fn json(&self) -> Value {
        serde_json::to_value(&self.settings).unwrap_or_default()
    }

    fn set_json(&mut self, fields: &[(&str, Value)]) -> bool {
        let mut json = self.json();
        let Value::Object(map) = &mut json else {
            return false;
        };
        for (name, value) in fields {
            map.insert((*name).to_string(), value.clone());
        }
        match serde_json::from_value::<T>(json) {
            Ok(settings) => {
                self.settings = settings.clamped();
                true
            }
            Err(_) => false,
        }
    }

    fn built_in(&self) -> Vec<(&'static str, bool)> {
        T::built_in()
            .into_iter()
            .map(|b| (b.name, b.settings.needs_media()))
            .collect()
    }

    fn yours(&self) -> Vec<&str> {
        self.presets.iter().map(|p| p.name.as_str()).collect()
    }

    fn presets(&self) -> &[Preset] {
        &self.presets
    }

    fn presets_mut(&mut self) -> &mut Vec<Preset> {
        &mut self.presets
    }

    fn selected(&self) -> PresetId {
        self.selected.clone().unwrap_or_else(Self::default_id)
    }

    fn set_selected(&mut self, id: Option<PresetId>) {
        self.selected = id;
    }

    fn selected_name(&self) -> String {
        match self.selected() {
            PresetId::BuiltIn(name) => name,
            PresetId::Yours(i) => self
                .presets
                .get(i)
                .map(|p| p.name.clone())
                .unwrap_or_default(),
        }
    }

    fn edited(&self, fill: Fill<'_>) -> bool {
        self.sets(&self.selected(), fill)
            .is_none_or(|sets| !holds(&self.settings, &sets, fill))
    }

    fn settle(&mut self, fill: Fill<'_>) {
        if self.selected.as_ref().is_some_and(|id| self.exists(id)) {
            return;
        }
        let yours = (0..self.presets.len()).map(PresetId::Yours);
        let built_in = T::built_in()
            .into_iter()
            .map(|b| PresetId::BuiltIn(b.name.into()));
        let found = yours.chain(built_in).find(|id| {
            self.sets(id, fill)
                .is_some_and(|sets| holds(&self.settings, &sets, fill))
        });
        self.selected = Some(found.unwrap_or_else(Self::default_id));
    }

    fn select(&mut self, id: &PresetId, fill: Fill<'_>) -> bool {
        let Some(sets) = self.sets(id, fill) else {
            return false;
        };
        self.settings = applied(&self.settings, &sets, fill);
        self.selected = Some(id.clone());
        true
    }

    fn discard(&mut self, fill: Fill<'_>) {
        let id = self.selected();
        self.select(&id, fill);
    }

    fn save(&mut self, fill: Fill<'_>) -> bool {
        let PresetId::Yours(i) = self.selected() else {
            return false;
        };
        let Some(preset) = self.presets.get(i) else {
            return false;
        };
        let settings = if preset.complete {
            whole(&self.settings)
        } else {
            let parts = leaves::<T>(&preset.settings).into_iter().collect();
            pick(&self.settings, &parts, fill)
        };
        self.presets[i].settings = settings;
        true
    }

    fn save_new(&mut self) -> usize {
        self.push(whole(&self.settings), true)
    }

    fn save_picked(&mut self, parts: &BTreeSet<Part>, fill: Fill<'_>) -> usize {
        let settings = pick(&self.settings, parts, fill);
        self.push(settings, false)
    }

    fn parts(&self, fill: Fill<'_>) -> BTreeSet<Part> {
        let json = T::filled(whole(&self.settings), &BTreeSet::new(), fill);
        leaves::<T>(&json).into_iter().collect()
    }

    fn differing(&self, fill: Fill<'_>) -> BTreeSet<Part> {
        let base = match self.sets(&self.selected(), fill) {
            Some(sets) => applied(&T::default(), &sets, fill),
            None => T::default(),
        };
        let parts = self.parts(fill);
        let also = entries::<T>(&parts);
        let now = T::filled(to_map(&self.settings), &also, fill);
        let base = T::filled(to_map(&base), &also, fill);
        parts
            .into_iter()
            .filter(|p| get(&now, p) != get(&base, p))
            .collect()
    }

    fn pick(&self, parts: &BTreeSet<Part>, fill: Fill<'_>) -> Partial {
        pick(&self.settings, parts, fill)
    }

    fn apply(&mut self, partial: &Partial, fill: Fill<'_>) {
        let sets = explicit::<T>(partial, false, fill);
        self.settings = applied(&self.settings, &sets, fill);
    }

    fn holds(&self, id: &PresetId, changes: &Partial, fill: Fill<'_>) -> bool {
        let Some(mut sets) = self.sets(id, fill) else {
            return false;
        };
        sets.extend(explicit::<T>(changes, false, fill));
        holds(&self.settings, &sets, fill)
    }

    fn reset(&mut self) {
        self.settings = T::default();
        self.selected = Some(Self::default_id());
    }

    fn rename(&mut self, i: usize, name: &str) {
        if let Some(p) = self.presets.get_mut(i) {
            p.name = name.chars().take(MAX_NAME).collect();
        }
    }

    fn finish_rename(&mut self, i: usize) {
        let Some(p) = self.presets.get(i) else { return };
        let mut others = self.yours();
        others.remove(i);
        let name = tidy_name(&p.name, "Preset", &others);
        self.presets[i].name = name;
    }

    fn shift(&mut self, i: usize, delta: isize) -> usize {
        let Some(j) = i.checked_add_signed(delta) else {
            return i;
        };
        if i >= self.presets.len() || j >= self.presets.len() {
            return i;
        }
        self.presets.swap(i, j);
        self.selected = match self.selected.take() {
            Some(PresetId::Yours(k)) if k == i => Some(PresetId::Yours(j)),
            Some(PresetId::Yours(k)) if k == j => Some(PresetId::Yours(i)),
            other => other,
        };
        j
    }

    fn remove(&mut self, i: usize) {
        if i >= self.presets.len() {
            return;
        }
        self.presets.remove(i);
        self.selected = match self.selected.take() {
            Some(PresetId::Yours(k)) if k == i => None,
            Some(PresetId::Yours(k)) if k > i => Some(PresetId::Yours(k - 1)),
            other => other,
        };
    }
}

/// Every section.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct Sections {
    /// How the bars react to sound.
    pub sound: Section<TuningSettings>,
    /// Which visualizer, and its settings.
    pub visualizer: Section<VisualSettings>,
    /// The palette and the accent.
    pub colors: Section<ColorSettings>,
    /// Which background, its settings and effects.
    pub background: Section<BackgroundSettings>,
    /// How the current track is shown.
    pub now_playing: Section<NowPlayingSettings>,
    /// The seek bar and the buttons around it.
    pub playback: Section<PlaybackSettings>,
    /// The lyrics.
    pub lyrics: Section<LyricsSettings>,
    /// The keyboard and the mouse.
    pub controls: Section<ControlSettings>,
    /// Auto-hide and the window.
    pub general: Section<GeneralSettings>,
    /// The user's preset groups.
    pub groups: Vec<PresetGroup>,
    /// What the settings file says of the presets and groups in files, until those
    /// are read (see [`Sections::take_files`]).
    listed: Listed,
}

/// Presets of several sections, to load together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresetGroup {
    /// The name the user gave it (at most 40 characters when typed), which is also
    /// its file's.
    pub name: String,
    /// The preset of each section in it. The other sections are left as they are.
    pub presets: BTreeMap<SectionId, GroupPreset>,
    /// The songs it's for: it's used while one of them plays.
    pub songs: Vec<Song>,
    /// Its file in the presets folder, once it has one.
    pub file: Option<PathBuf>,
}

/// A section's preset in a group, and the settings the group changes on top of it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupPreset {
    /// The preset.
    pub preset: PresetId,
    /// What the group changes on top of it.
    pub changes: Partial,
}

/// A section's preset in a group, by name, the way files have it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupEntry {
    /// The preset.
    #[serde(flatten)]
    pub preset: PresetName,
    /// What the group changes on top of the preset.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub changes: Partial,
}

/// What's in a file of the presets folder.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// A section's preset.
    Preset(SectionId, Preset),
    /// A group.
    Group {
        /// The file's name.
        name: String,
        /// Each section's preset, by name, and what the group changes on top of it.
        presets: BTreeMap<SectionId, GroupEntry>,
        /// The songs it's for.
        songs: Vec<Song>,
        /// Where it is.
        file: PathBuf,
    },
}

/// The presets and groups the settings file names, before their files are read.
#[derive(Clone, Debug, Default, PartialEq)]
struct Listed {
    /// Each section's presets by name, in their order.
    order: BTreeMap<SectionId, Vec<String>>,
    /// The one of the user's in use, by name.
    selected: BTreeMap<SectionId, String>,
    /// The groups by name, in their order, with those kept in the settings file (their
    /// presets and songs).
    groups: Vec<(String, Option<KeptGroup>)>,
}

/// A group kept in the settings file: its presets and songs.
type KeptGroup = (BTreeMap<SectionId, GroupEntry>, Vec<Song>);

impl Sections {
    /// A section's presets.
    pub fn get(&self, id: SectionId) -> &dyn SectionPresets {
        match id {
            SectionId::Sound => &self.sound,
            SectionId::Visualizer => &self.visualizer,
            SectionId::Colors => &self.colors,
            SectionId::Background => &self.background,
            SectionId::NowPlaying => &self.now_playing,
            SectionId::Playback => &self.playback,
            SectionId::Lyrics => &self.lyrics,
            SectionId::Controls => &self.controls,
            SectionId::General => &self.general,
        }
    }

    /// A section's presets, to change them.
    pub fn get_mut(&mut self, id: SectionId) -> &mut dyn SectionPresets {
        match id {
            SectionId::Sound => &mut self.sound,
            SectionId::Visualizer => &mut self.visualizer,
            SectionId::Colors => &mut self.colors,
            SectionId::Background => &mut self.background,
            SectionId::NowPlaying => &mut self.now_playing,
            SectionId::Playback => &mut self.playback,
            SectionId::Lyrics => &mut self.lyrics,
            SectionId::Controls => &mut self.controls,
            SectionId::General => &mut self.general,
        }
    }

    /// Settle every section (see [`SectionPresets::settle`]).
    pub fn settle(&mut self, fill: Fill<'_>) {
        for id in SectionId::ALL {
            self.get_mut(id).settle(fill);
        }
    }

    /// Move one of a section's presets up (-1) or down (+1), and keep the groups it's
    /// in on it. Returns its new place.
    pub fn move_preset(&mut self, id: SectionId, i: usize, delta: isize) -> usize {
        let j = self.get_mut(id).shift(i, delta);
        if i != j {
            for g in self
                .groups
                .iter_mut()
                .filter_map(|g| g.presets.get_mut(&id))
            {
                match &mut g.preset {
                    PresetId::Yours(k) if *k == i => *k = j,
                    PresetId::Yours(k) if *k == j => *k = i,
                    _ => {}
                }
            }
        }
        j
    }

    /// Delete one of a section's presets, and take it out of the groups it's in.
    pub fn remove_preset(&mut self, id: SectionId, i: usize) {
        if i >= self.get(id).yours().len() {
            return;
        }
        self.get_mut(id).remove(i);
        for g in &mut self.groups {
            match g.presets.get_mut(&id).map(|g| &mut g.preset) {
                Some(PresetId::Yours(k)) if *k == i => {
                    g.presets.remove(&id);
                }
                Some(PresetId::Yours(k)) if *k > i => *k -= 1,
                _ => {}
            }
        }
    }

    /// Make a group of the presets in use in `sections`, with what's changed since
    /// each was loaded. Returns its place.
    pub fn new_group(&mut self, sections: &[SectionId], fill: Fill<'_>) -> usize {
        let names: Vec<&str> = self.groups.iter().map(|g| g.name.as_str()).collect();
        let name = next_name("Group", &names);
        let presets = sections
            .iter()
            .map(|&id| {
                let section = self.get(id);
                let changes = section.pick(&section.differing(fill), fill);
                let preset = section.selected();
                (id, GroupPreset { preset, changes })
            })
            .collect();
        self.groups.push(PresetGroup {
            name,
            presets,
            songs: Vec::new(),
            file: None,
        });
        self.groups.len() - 1
    }

    /// Load every preset of a group, and what it changes. Returns whether it exists.
    pub fn select_group(&mut self, i: usize, fill: Fill<'_>) -> bool {
        let Some(group) = self.groups.get(i) else {
            return false;
        };
        for (id, g) in group.presets.clone() {
            let section = self.get_mut(id);
            section.select(&g.preset, fill);
            if !g.changes.is_empty() {
                section.apply(&g.changes, fill);
            }
        }
        true
    }

    /// Whether the settings are a group's, with nothing changed since.
    pub fn group_in_use(&self, i: usize, fill: Fill<'_>) -> bool {
        self.groups.get(i).is_some_and(|g| {
            !g.presets.is_empty()
                && g.presets.iter().all(|(&id, g)| {
                    let section = self.get(id);
                    section.selected() == g.preset && section.holds(&g.preset, &g.changes, fill)
                })
        })
    }

    /// Put a section's preset into a group (as it is), or take the section out of it.
    pub fn set_in_group(&mut self, i: usize, id: SectionId, preset: Option<PresetId>) {
        if let Some(g) = self.groups.get_mut(i) {
            match preset {
                Some(preset) => {
                    let changes = Partial::new();
                    g.presets.insert(id, GroupPreset { preset, changes });
                }
                None => {
                    g.presets.remove(&id);
                }
            }
        }
    }

    /// Rename a group.
    pub fn rename_group(&mut self, i: usize, name: &str) {
        if let Some(g) = self.groups.get_mut(i) {
            g.name = name.chars().take(MAX_NAME).collect();
        }
    }

    /// Tidy a group's name after typing (see [`tidy_name`]).
    pub fn finish_group(&mut self, i: usize) {
        let Some(name) = self.groups.get(i).map(|g| g.name.clone()) else {
            return;
        };
        let others: Vec<&str> = (self.groups.iter().enumerate())
            .filter(|(k, _)| *k != i)
            .map(|(_, g)| g.name.as_str())
            .collect();
        self.groups[i].name = tidy_name(&name, "Group", &others);
    }

    /// Move a group up (-1) or down (+1). Returns its new place.
    pub fn move_group(&mut self, i: usize, delta: isize) -> usize {
        match i.checked_add_signed(delta) {
            Some(j) if i < self.groups.len() && j < self.groups.len() => {
                self.groups.swap(i, j);
                j
            }
            _ => i,
        }
    }

    /// Delete a group (not the presets in it).
    pub fn remove_group(&mut self, i: usize) {
        if i < self.groups.len() {
            self.groups.remove(i);
        }
    }

    /// A preset by its name.
    pub fn name_of(&self, id: SectionId, preset: &PresetId) -> Option<PresetName> {
        Some(match preset {
            PresetId::BuiltIn(name) => PresetName::BuiltIn(name.clone()),
            PresetId::Yours(i) => PresetName::Yours(self.get(id).yours().get(*i)?.to_string()),
        })
    }

    /// The preset a name is, if there's one.
    fn find(&self, id: SectionId, name: &PresetName) -> Option<PresetId> {
        let section = self.get(id);
        match name {
            PresetName::BuiltIn(n) => (section.built_in().iter())
                .any(|(b, _)| b == n)
                .then(|| PresetId::BuiltIn(n.clone())),
            PresetName::Yours(n) => (section.yours().iter())
                .position(|y| y == n)
                .map(PresetId::Yours),
        }
    }

    /// A group's presets by name, the way its file has them.
    pub fn group_entries(&self, g: &PresetGroup) -> BTreeMap<SectionId, GroupEntry> {
        (g.presets.iter())
            .filter_map(|(&id, p)| {
                let preset = self.name_of(id, &p.preset)?;
                let changes = p.changes.clone();
                Some((id, GroupEntry { preset, changes }))
            })
            .collect()
    }

    /// Bring in the presets and groups of the presets folder: those the settings file
    /// names, in its order, then any others, by name. Names are made unique, and what
    /// groups name but isn't there is left out of them. Once the settings file's list
    /// is taken, with no files, it changes nothing.
    pub fn take_files(&mut self, found: Vec<Found>) {
        let listed = std::mem::take(&mut self.listed);
        // Each group's name, presets, songs and file.
        type Listing = (
            String,
            BTreeMap<SectionId, GroupEntry>,
            Vec<Song>,
            Option<PathBuf>,
        );
        let mut groups: Vec<Listing> = (listed.groups.iter())
            .filter_map(|(name, here)| {
                let (presets, songs) = here.clone()?;
                Some((name.clone(), presets, songs, None))
            })
            .collect();
        // How many each section had before the files.
        let had: BTreeMap<SectionId, usize> = (SectionId::ALL.into_iter())
            .map(|id| (id, self.get(id).presets().len()))
            .collect();
        let mut added: BTreeSet<SectionId> = BTreeSet::new();
        for f in found {
            match f {
                Found::Preset(id, preset) => {
                    self.get_mut(id).presets_mut().push(preset);
                    added.insert(id);
                }
                Found::Group {
                    name,
                    presets,
                    songs,
                    file,
                } => groups.push((name, presets, songs, Some(file))),
            }
        }
        // Where one goes: in the settings file's order, or (without one) where it
        // was; the others after, by name.
        fn place(order: Option<&Vec<String>>, had: usize, i: usize, name: &str) -> (usize, String) {
            let at = match order {
                Some(order) => order.iter().position(|n| n == name),
                None => (i < had).then_some(i),
            };
            match at {
                Some(at) => (at, String::new()),
                None => (usize::MAX, name.to_lowercase()),
            }
        }
        // Each section's presets by the names they came with (groups and the settings
        // file use those), in their new order.
        let mut named: BTreeMap<SectionId, Vec<String>> = BTreeMap::new();
        for id in SectionId::ALL {
            let order = listed.order.get(&id);
            let section = self.get_mut(id);
            if order.is_some() || added.contains(&id) {
                let had = had[&id];
                let mut list: Vec<(usize, Preset)> = std::mem::take(section.presets_mut())
                    .into_iter()
                    .enumerate()
                    .collect();
                list.sort_by_cached_key(|(i, p)| place(order, had, *i, &p.name));
                let moved: Vec<usize> = list.iter().map(|(i, _)| *i).collect();
                *section.presets_mut() = list.into_iter().map(|(_, p)| p).collect();
                // What pointed to one by its place, still does.
                if let PresetId::Yours(i) = section.selected() {
                    let at = moved.iter().position(|&was| was == i);
                    section.set_selected(at.map(PresetId::Yours));
                }
                for g in self
                    .groups
                    .iter_mut()
                    .filter_map(|g| g.presets.get_mut(&id))
                {
                    if let PresetId::Yours(i) = &mut g.preset
                        && let Some(at) = moved.iter().position(|was| was == i)
                    {
                        *i = at;
                    }
                }
            }
            let section = self.get_mut(id);
            let names: Vec<String> = section.yours().iter().map(|n| n.to_string()).collect();
            if let Some(name) = listed.selected.get(&id) {
                let at = names.iter().position(|n| n == name);
                section.set_selected(at.map(PresetId::Yours));
            }
            let list = section.presets_mut();
            for i in 0..list.len() {
                let others: Vec<&str> = list[..i].iter().map(|p| p.name.as_str()).collect();
                let name = tidy_name(&list[i].name, "Preset", &others);
                list[i].name = name;
            }
            named.insert(id, names);
        }
        let order: Vec<String> = listed.groups.iter().map(|(n, _)| n.clone()).collect();
        groups.sort_by_cached_key(|(name, ..)| place(Some(&order), 0, 0, name));
        for (name, entries, songs, file) in groups {
            let others: Vec<&str> = self.groups.iter().map(|g| g.name.as_str()).collect();
            let name = tidy_name(&name, "Group", &others);
            let presets = (entries.into_iter())
                .filter_map(|(id, e)| {
                    let preset = match &e.preset {
                        PresetName::Yours(n) => {
                            PresetId::Yours(named.get(&id)?.iter().position(|m| m == n)?)
                        }
                        built_in => self.find(id, built_in)?,
                    };
                    let changes = e.changes;
                    Some((id, GroupPreset { preset, changes }))
                })
                .collect();
            self.groups.push(PresetGroup {
                name,
                presets,
                songs,
                file,
            });
        }
    }

    /// Take the presets and groups from the folder again (it was changed by hand),
    /// keeping the settings, the order, and what's in use.
    pub fn reload(&mut self, found: Vec<Found>) {
        let mut fresh = Sections::from(Saved::from(self.clone()));
        fresh.take_files(found);
        *self = fresh;
    }

    /// Put the settings back as they were in `before`, and the presets in use (those
    /// still there): Cancel. The presets themselves are files, and stay as they are.
    pub fn restore(&mut self, before: &Sections) {
        for id in SectionId::ALL {
            self.restore_section(before, id);
        }
    }

    /// The same for one section.
    pub fn restore_section(&mut self, before: &Sections, id: SectionId) {
        let was = before.get(id);
        let Value::Object(fields) = was.json() else {
            return;
        };
        let fields: Vec<(&str, Value)> = fields
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        let selected = (before.name_of(id, &was.selected())).and_then(|name| self.find(id, &name));
        let section = self.get_mut(id);
        section.set_json(&fields);
        section.set_selected(selected);
    }

    /// Whether a section's settings, or the preset in use, differ from `other`'s.
    pub fn section_differs(&self, other: &Sections, id: SectionId) -> bool {
        let (a, b) = (self.get(id), other.get(id));
        a.selected() != b.selected() || a.json() != b.json()
    }

    /// The first group, and the first preset of each section, that are for `song`.
    pub fn for_song(&self, song: &Song) -> (Option<usize>, Vec<(SectionId, usize)>) {
        let is_for = |songs: &[Song]| songs.iter().any(|s| s.is_song(song));
        let group = self.groups.iter().position(|g| is_for(&g.songs));
        let presets = (SectionId::ALL.into_iter())
            .filter_map(|id| {
                let i = self
                    .get(id)
                    .presets()
                    .iter()
                    .position(|p| is_for(&p.songs))?;
                Some((id, i))
            })
            .collect();
        (group, presets)
    }

    /// Bring everything back into range, and take presets that don't exist out of the
    /// groups.
    pub fn clamped(self) -> Self {
        let mut out = self.in_range();
        let mut groups = std::mem::take(&mut out.groups);
        for g in &mut groups {
            g.presets.retain(|&id, g| match &g.preset {
                PresetId::Yours(i) => *i < out.get(id).yours().len(),
                PresetId::BuiltIn(name) => (out.get(id).built_in().iter()).any(|(n, _)| n == name),
            });
        }
        out.groups = groups;
        out
    }

    fn in_range(self) -> Self {
        Self {
            sound: self.sound.clamped(),
            visualizer: self.visualizer.clamped(),
            colors: self.colors.clamped(),
            background: self.background.clamped(),
            now_playing: self.now_playing.clamped(),
            playback: self.playback.clamped(),
            lyrics: self.lyrics.clamped(),
            controls: self.controls.clamped(),
            general: self.general.clamped(),
            groups: self.groups,
            listed: self.listed,
        }
    }
}

/// [`Sections`] the way the settings file has them: each section's settings, its
/// presets by name in their order (or whole, for one without a file), and the one in
/// use by name; the groups the same way.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    sound: SavedSection<TuningSettings>,
    visualizer: SavedSection<VisualSettings>,
    colors: SavedSection<ColorSettings>,
    background: SavedSection<BackgroundSettings>,
    now_playing: SavedSection<NowPlayingSettings>,
    playback: SavedSection<PlaybackSettings>,
    lyrics: SavedSection<LyricsSettings>,
    controls: SavedSection<ControlSettings>,
    /// Saved as "window" before it was renamed.
    #[serde(alias = "window")]
    general: SavedSection<GeneralSettings>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    groups: Vec<SavedGroup>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SavedSection<T> {
    settings: T,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    presets: Vec<SavedPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected: Option<PresetName>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum SavedPreset {
    /// One in the presets folder, by its name.
    File(String),
    /// One kept here: from before presets were files, or its file couldn't be
    /// written.
    Here {
        name: String,
        settings: Partial,
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        complete: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        songs: Vec<Song>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum SavedGroup {
    File(String),
    Here {
        name: String,
        presets: BTreeMap<SectionId, GroupEntry>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        songs: Vec<Song>,
    },
}

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

impl<T: SectionSettings> SavedSection<T> {
    fn take(self, id: SectionId, listed: &mut Listed) -> Section<T> {
        let mut presets = Vec::new();
        let mut order = Vec::new();
        for p in self.presets {
            match p {
                SavedPreset::File(name) => order.push(name),
                SavedPreset::Here {
                    name,
                    settings,
                    complete,
                    songs,
                } => {
                    order.push(name.clone());
                    presets.push(Preset {
                        name,
                        settings,
                        complete,
                        songs,
                        file: None,
                    });
                }
            }
        }
        listed.order.insert(id, order);
        let selected = match self.selected {
            Some(PresetName::BuiltIn(name)) => Some(PresetId::BuiltIn(name)),
            Some(PresetName::Yours(name)) => {
                listed.selected.insert(id, name);
                None
            }
            None => None,
        };
        Section {
            settings: self.settings,
            presets,
            selected,
        }
    }

    fn of(s: Section<T>) -> Self {
        let selected = match &s.selected {
            Some(PresetId::BuiltIn(name)) => Some(PresetName::BuiltIn(name.clone())),
            Some(PresetId::Yours(i)) => {
                (s.presets.get(*i)).map(|p| PresetName::Yours(p.name.clone()))
            }
            None => None,
        };
        let presets = (s.presets.into_iter())
            .map(|p| match p.file {
                Some(_) => SavedPreset::File(p.name),
                None => SavedPreset::Here {
                    name: p.name,
                    settings: p.settings,
                    complete: p.complete,
                    songs: p.songs,
                },
            })
            .collect();
        Self {
            settings: s.settings,
            presets,
            selected,
        }
    }
}

impl From<Saved> for Sections {
    fn from(s: Saved) -> Self {
        let mut listed = Listed::default();
        let mut out = Sections {
            sound: s.sound.take(SectionId::Sound, &mut listed),
            visualizer: s.visualizer.take(SectionId::Visualizer, &mut listed),
            colors: s.colors.take(SectionId::Colors, &mut listed),
            background: s.background.take(SectionId::Background, &mut listed),
            now_playing: s.now_playing.take(SectionId::NowPlaying, &mut listed),
            playback: s.playback.take(SectionId::Playback, &mut listed),
            lyrics: s.lyrics.take(SectionId::Lyrics, &mut listed),
            controls: s.controls.take(SectionId::Controls, &mut listed),
            general: s.general.take(SectionId::General, &mut listed),
            groups: Vec::new(),
            listed: Listed::default(),
        };
        listed.groups = (s.groups.into_iter())
            .map(|g| match g {
                SavedGroup::File(name) => (name, None),
                SavedGroup::Here {
                    name,
                    presets,
                    songs,
                } => (name, Some((presets, songs))),
            })
            .collect();
        out.listed = listed;
        out
    }
}

impl From<Sections> for Saved {
    fn from(s: Sections) -> Self {
        let groups = (s.groups.iter())
            .map(|g| match g.file {
                Some(_) => SavedGroup::File(g.name.clone()),
                None => SavedGroup::Here {
                    name: g.name.clone(),
                    presets: s.group_entries(g),
                    songs: g.songs.clone(),
                },
            })
            .collect();
        Saved {
            sound: SavedSection::of(s.sound),
            visualizer: SavedSection::of(s.visualizer),
            colors: SavedSection::of(s.colors),
            background: SavedSection::of(s.background),
            now_playing: SavedSection::of(s.now_playing),
            playback: SavedSection::of(s.playback),
            lyrics: SavedSection::of(s.lyrics),
            controls: SavedSection::of(s.controls),
            general: SavedSection::of(s.general),
            groups,
        }
    }
}

// ---------------------------------------------------------------------------
// What each section's presets hold, and the ones that come with Undavi

fn built_in<T>(name: &'static str, settings: T) -> BuiltIn<T> {
    BuiltIn { name, settings }
}

impl SectionSettings for TuningSettings {
    fn built_in() -> Vec<BuiltIn<Self>> {
        let d = Self::default;
        vec![
            built_in("Balanced", d()),
            built_in(
                "Punchy",
                Self {
                    spread: 20,
                    rise_ms: 6,
                    fall_ms: 130,
                    contrast: 68,
                    detail: Detail::Fast,
                    ..d()
                },
            ),
            built_in(
                "Smooth",
                Self {
                    spread: 75,
                    rise_ms: 30,
                    fall_ms: 420,
                    contrast: 42,
                    ..d()
                },
            ),
            built_in(
                "Bass heavy",
                Self {
                    bass_db: 9,
                    highs_db: -5,
                    ..d()
                },
            ),
            built_in(
                "Quiet music",
                Self {
                    auto_gain: true,
                    floor_db: -90,
                    gate_db: -85,
                    beat_sensitivity: 65,
                    ..d()
                },
            ),
        ]
    }

    fn clamped(self) -> Self {
        TuningSettings::clamped(self)
    }
}

/// One shader's values, for a built-in preset.
fn values(shader: &str, pairs: &[(&str, Value)]) -> BTreeMap<String, ShaderValues> {
    if pairs.is_empty() {
        return Default::default();
    }
    let values = pairs
        .iter()
        .map(|(id, v)| ((*id).to_string(), v.clone()))
        .collect();
    [(shader.to_string(), values)].into_iter().collect()
}

/// The shaders a section's look is made of: the picked one, and its effects.
fn in_use<'a>(shader: &'a str, effects: &'a [ShaderEffect]) -> impl Iterator<Item = &'a str> {
    std::iter::once(shader).chain(effects.iter().map(|e| e.name.as_str()))
}

/// Only the values of the shaders in use: what a preset stores.
fn picked<'a>(
    names: impl Iterator<Item = &'a str>,
    all: &BTreeMap<String, ShaderValues>,
) -> BTreeMap<String, ShaderValues> {
    names
        .filter_map(|name| {
            all.get(name)
                .filter(|v| !v.is_empty())
                .map(|v| (name.to_string(), v.clone()))
        })
        .collect()
}

/// The shaders some saved settings use: their style (`shader`), and their effects.
pub(super) fn shaders_used(settings: &Partial) -> impl Iterator<Item = &str> {
    let shader = settings.get("shader").and_then(Value::as_str);
    let effects = (settings
        .get("effects")
        .and_then(Value::as_array)
        .into_iter())
    .flatten()
    .filter_map(|e| e.get("name")?.as_str());
    shader.into_iter().chain(effects)
}

/// Saved settings with every shader's values filled in: the shader and the effects in
/// use, those with values saved, and `also`.
fn shaders_filled(mut json: Partial, also: &BTreeSet<String>, fill: Fill<'_>) -> Partial {
    let mut names = also.clone();
    names.extend(shaders_used(&json).map(str::to_string));
    let mut values = match json.remove("values") {
        Some(Value::Object(values)) => values,
        _ => Partial::new(),
    };
    names.extend(values.keys().cloned());
    for name in names {
        let saved: ShaderValues = (values.get(&name))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if let Ok(v) = serde_json::to_value(fill(&name, &saved)) {
            values.insert(name, v);
        }
    }
    json.insert("values".into(), Value::Object(values));
    json
}

impl SectionSettings for VisualSettings {
    fn built_in() -> Vec<BuiltIn<Self>> {
        let look = |shader: &str, pairs: &[(&str, Value)]| Self {
            shader: shader.into(),
            effects: Vec::new(),
            values: values(shader, pairs),
        };
        vec![
            built_in("Classic", look("bars", &[])),
            built_in("Upright", look("bars", &[("mirror", "Off".into())])),
            built_in(
                "Dense",
                look(
                    "bars",
                    &[
                        ("bar_count", 96.into()),
                        ("bar_width", 4.into()),
                        ("spacing", 4.into()),
                    ],
                ),
            ),
            built_in(
                "Chunky",
                look(
                    "bars",
                    &[
                        ("bar_count", 24.into()),
                        ("bar_width", 16.into()),
                        ("spacing", 14.into()),
                        ("corners", "Rounded".into()),
                    ],
                ),
            ),
            built_in(
                "LED meter",
                look(
                    "bars",
                    &[
                        ("mirror", "Off".into()),
                        ("bar_count", 32.into()),
                        ("bar_width", 14.into()),
                        ("segments", true.into()),
                        ("peak_caps", true.into()),
                    ],
                ),
            ),
            built_in(
                "Radial",
                look(
                    "radial",
                    &[
                        ("bar_count", 72.into()),
                        ("bar_width", 6.into()),
                        ("corners", "Pill".into()),
                        ("mirror", "Left/right".into()),
                    ],
                ),
            ),
            built_in("Wave", look("wave", &[("bar_width", 5.into())])),
        ]
    }

    const SPARSE: &'static [(&'static str, usize)] = &[("values", 2)];

    fn for_preset(&self) -> Self {
        Self {
            values: picked(in_use(&self.shader, &self.effects), &self.values),
            ..self.clone()
        }
    }

    fn filled(json: Partial, also: &BTreeSet<String>, fill: Fill<'_>) -> Partial {
        shaders_filled(json, also, fill)
    }
}

impl SectionSettings for ColorSettings {
    fn built_in() -> Vec<BuiltIn<Self>> {
        let colors = |palette, accent| Self {
            palette,
            accent,
            ..Self::default()
        };
        vec![
            built_in("Undavi", colors(Palette::Undavi, Accent::Sky)),
            built_in("Silver", colors(Palette::Silver, Accent::White)),
            built_in("Aurora", colors(Palette::Aurora, Accent::Mint)),
            built_in("Ember", colors(Palette::Ember, Accent::Rose)),
            built_in("Album art", colors(Palette::Album, Accent::Album)),
        ]
    }

    fn needs_media(&self) -> bool {
        self.palette == Palette::Album || self.accent == Accent::Album
    }
}

impl SectionSettings for BackgroundSettings {
    fn built_in() -> Vec<BuiltIn<Self>> {
        let look = |shader: &str, pairs: &[(&str, Value)]| Self {
            shader: shader.into(),
            values: values(shader, pairs),
            ..Self::default()
        };
        vec![
            built_in("Album art", look("album-art", &[])),
            built_in(
                "Vivid",
                Self {
                    dim_pct: 35,
                    saturation: 135,
                    contrast: 110,
                    ..look("album-art", &[("blur", 50.into())])
                },
            ),
            built_in(
                "Liquid",
                look(
                    "album-art",
                    &[
                        ("arrangement", "Single".into()),
                        ("animated", true.into()),
                        ("animation", "Liquid".into()),
                        ("blur", 40.into()),
                    ],
                ),
            ),
            built_in("Ambient", look("ambient", &[])),
            built_in("Solid", look("solid", &[])),
        ]
    }

    fn clamped(self) -> Self {
        BackgroundSettings::clamped(self)
    }

    const SPARSE: &'static [(&'static str, usize)] = &[("values", 2)];

    fn for_preset(&self) -> Self {
        Self {
            values: picked(in_use(&self.shader, &self.effects), &self.values),
            ..self.clone()
        }
    }

    fn filled(json: Partial, also: &BTreeSet<String>, fill: Fill<'_>) -> Partial {
        shaders_filled(json, also, fill)
    }
}

impl SectionSettings for NowPlayingSettings {
    fn built_in() -> Vec<BuiltIn<Self>> {
        let mode = |mode| Self {
            mode,
            ..Self::default()
        };
        vec![
            built_in("Header", mode(NowPlayingMode::Header)),
            built_in("Spotlight", mode(NowPlayingMode::Spotlight)),
            built_in("Minimal", mode(NowPlayingMode::Minimal)),
        ]
    }
}

impl SectionSettings for PlaybackSettings {
    fn built_in() -> Vec<BuiltIn<Self>> {
        let style = |style, compact| Self {
            style,
            compact,
            ..Self::default()
        };
        vec![
            built_in("Open", style(PlaybackStyle::Open, false)),
            built_in("Card", style(PlaybackStyle::Card, false)),
            built_in("Dock", style(PlaybackStyle::Dock, false)),
            built_in("Compact", style(PlaybackStyle::Card, true)),
        ]
    }

    fn clamped(self) -> Self {
        PlaybackSettings::clamped(self)
    }

    fn needs_media(&self) -> bool {
        true
    }
}

impl SectionSettings for LyricsSettings {
    fn built_in() -> Vec<BuiltIn<Self>> {
        vec![
            built_in("Standard", Self::default()),
            built_in(
                "Large",
                Self {
                    size: 135,
                    glow: 80,
                    ..Self::default()
                },
            ),
            built_in(
                "Subtle",
                Self {
                    size: 85,
                    glow: 0,
                    ..Self::default()
                },
            ),
        ]
    }

    fn clamped(self) -> Self {
        LyricsSettings::clamped(self)
    }

    fn needs_media(&self) -> bool {
        true
    }
}

impl SectionSettings for ControlSettings {
    /// Only the changed shortcuts are saved.
    const SPARSE: &'static [(&'static str, usize)] = &[("shortcuts", 1)];

    fn filled(mut json: Partial, _: &BTreeSet<String>, _: Fill<'_>) -> Partial {
        let shortcuts: Shortcuts = (json.get("shortcuts"))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let every: Partial = (Action::ALL.into_iter())
            .map(|a| (a.id().to_string(), Value::from(shortcuts.saved(a))))
            .collect();
        json.insert("shortcuts".into(), Value::Object(every));
        json
    }

    fn built_in() -> Vec<BuiltIn<Self>> {
        vec![built_in("Standard", Self::default())]
    }

    fn clamped(self) -> Self {
        ControlSettings::clamped(self)
    }
}

impl SectionSettings for GeneralSettings {
    /// "Always on top" is about this window rather than the look, so presets
    /// leave it as it is.
    const LEFT_OUT: &'static [&'static str] = &["always_on_top"];

    fn built_in() -> Vec<BuiltIn<Self>> {
        vec![
            built_in("Standard", Self::default()),
            built_in(
                "Always visible",
                Self {
                    auto_hide: false,
                    ..Self::default()
                },
            ),
            built_in(
                "Battery saver",
                Self {
                    frame_rate: FrameRate::Fps30,
                    ..Self::default()
                },
            ),
        ]
    }

    fn clamped(self) -> Self {
        GeneralSettings::clamped(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn as_is(_: &str, values: &ShaderValues) -> ShaderValues {
        values.clone()
    }

    #[test]
    fn a_song_is_its_title_artist_and_album_whatever_the_case() {
        let song = Song::new(" Somewhere, slowly ", "Luna Bay", "Moon / Tide");
        assert_eq!(song.title, "Somewhere, slowly");
        assert!(song.is("SOMEWHERE, SLOWLY", " luna bay", "moon / tide "));
        assert!(Song::new("Éclair", "", "").is("éCLAIR", "", ""));
        assert!(!song.is("Somewhere, slowly", "Luna Bay", "Singles"));
        assert!(!song.is("Somewhere", "Luna Bay", "Moon / Tide"));
    }

    #[test]
    fn the_first_group_and_presets_for_a_song_are_its_own() {
        let song = Song::new("Somewhere, slowly", "Luna Bay", "Moon / Tide");
        let other = Song::new("Another", "Luna Bay", "Moon / Tide");
        let mut s = Sections::default();
        let preset = |name: &str, songs: Vec<Song>| Preset {
            name: name.into(),
            songs,
            ..Preset::default()
        };
        s.visualizer.presets_mut().extend([
            preset("Not for it", vec![other.clone()]),
            preset("For it", vec![other.clone(), song.clone()]),
            preset("For it too", vec![song.clone()]),
        ]);
        s.colors
            .presets_mut()
            .push(preset("Colors for it", vec![song.clone()]));
        let group = |name: &str, songs: Vec<Song>| PresetGroup {
            name: name.into(),
            songs,
            ..PresetGroup::default()
        };
        s.groups.extend([
            group("Not for it", Vec::new()),
            group("For it", vec![song.clone()]),
        ]);
        assert_eq!(
            s.for_song(&song),
            (
                Some(1),
                vec![(SectionId::Visualizer, 1), (SectionId::Colors, 0)]
            )
        );
        assert_eq!(s.for_song(&Song::new("Gone", "", "")), (None, Vec::new()));
    }

    #[test]
    fn a_preset_without_a_file_keeps_its_songs_in_the_settings_file() {
        let song = Song::new("Somewhere, slowly", "Luna Bay", "Moon / Tide");
        let mut s = Sections::default();
        s.sound.presets_mut().push(Preset {
            name: "Mine".into(),
            songs: vec![song.clone()],
            ..Preset::default()
        });
        s.groups.push(PresetGroup {
            name: "Night".into(),
            songs: vec![song.clone()],
            ..PresetGroup::default()
        });
        let mut back: Sections = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        back.take_files(Vec::new());
        assert_eq!(back.sound.presets()[0].songs, std::slice::from_ref(&song));
        assert_eq!(back.groups[0].songs, [song]);
    }

    /// What two shaders and an effect declare: their settings, at their defaults.
    fn declared(shader: &str, values: &ShaderValues) -> ShaderValues {
        let defaults: &[(&str, Value)] = match shader {
            "bars" => &[("glow", Value::Bool(false)), ("bar_count", Value::from(43))],
            "wave" => &[("bar_width", Value::from(3))],
            "embers" => &[("amount", Value::from(60))],
            _ => &[],
        };
        let mut out: ShaderValues = defaults
            .iter()
            .map(|(id, v)| ((*id).to_string(), v.clone()))
            .collect();
        out.extend(values.clone());
        out
    }

    fn parts(list: &[&[&str]]) -> BTreeSet<Part> {
        list.iter()
            .map(|p| p.iter().map(|s| (*s).to_string()).collect())
            .collect()
    }

    fn object(v: Value) -> Partial {
        match v {
            Value::Object(map) => map,
            _ => Partial::new(),
        }
    }

    #[test]
    fn every_section_starts_on_an_unedited_preset() {
        let mut s = Sections::default();
        s.settle(&as_is);
        for id in SectionId::ALL {
            let section = s.get(id);
            assert!(!section.edited(&as_is), "{}", id.name());
            assert_eq!(
                section.selected_name(),
                section.built_in()[0].0,
                "{}",
                id.name()
            );
            assert!(section.differing(&as_is).is_empty(), "{}", id.name());
            // Every built-in preset loads, and is then the one in use.
            for (name, _) in s.get(id).built_in() {
                let mut s = s.clone();
                assert!(
                    s.get_mut(id)
                        .select(&PresetId::BuiltIn(name.into()), &as_is)
                );
                assert!(!s.get(id).edited(&as_is), "{} {name}", id.name());
                assert_eq!(s.get(id).selected_name(), name);
            }
        }
    }

    #[test]
    fn built_in_presets_cannot_be_overwritten() {
        let mut s = Section::<TuningSettings>::default();
        s.settle(&as_is);
        s.settings.sensitivity = 10;
        assert!(s.edited(&as_is));
        assert!(!s.save(&as_is));
        s.discard(&as_is);
        assert_eq!(s.settings, TuningSettings::default());
        assert!(!s.edited(&as_is));
    }

    #[test]
    fn saving_changing_and_discarding() {
        let mut s = Section::<TuningSettings>::default();
        s.settings.sensitivity = 10;
        assert_eq!(s.save_new(), 0);
        assert_eq!(s.selected_name(), "Preset 1");
        assert!(s.presets[0].complete);
        assert!(!s.edited(&as_is));
        s.settings.sensitivity = 20;
        assert!(s.edited(&as_is));
        assert!(s.save(&as_is));
        assert_eq!(s.presets[0].settings["sensitivity"], 20);
        s.settings.sensitivity = 30;
        s.discard(&as_is);
        assert_eq!(s.settings.sensitivity, 20);
        s.reset();
        assert_eq!(s.selected_name(), "Balanced");
    }

    #[test]
    fn a_preset_can_hold_only_some_settings() {
        let mut s = Section::<TuningSettings>::default();
        s.settle(&as_is);
        s.settings.sensitivity = 10;
        s.settings.spread = 80;
        assert_eq!(
            s.differing(&as_is),
            parts(&[&["sensitivity"], &["spread"]]),
            "what's changed from the preset in use"
        );
        let i = s.save_picked(&parts(&[&["sensitivity"]]), &as_is);
        let preset = &s.presets[i];
        assert!(!preset.complete);
        assert_eq!(preset.settings, object(json!({"sensitivity": 10})));
        // Only what it holds counts.
        assert!(!s.edited(&as_is));
        s.settings.spread = 20;
        assert!(!s.edited(&as_is), "it doesn't hold that");
        s.settings.sensitivity = 11;
        assert!(s.edited(&as_is));
        // Loading it changes what it holds, and leaves the rest.
        s.reset();
        s.settings.spread = 33;
        assert!(s.select(&PresetId::Yours(i), &as_is));
        assert_eq!((s.settings.sensitivity, s.settings.spread), (10, 33));
        // Saving it again keeps to what it holds.
        s.settings.sensitivity = 12;
        s.settings.contrast = 1;
        assert!(s.save(&as_is));
        assert_eq!(s.presets[i].settings, object(json!({"sensitivity": 12})));
        // What differs from a built-in one, from that one.
        assert!(s.select(&PresetId::BuiltIn("Punchy".into()), &as_is));
        s.settings.bass_db = 3;
        assert_eq!(s.differing(&as_is), parts(&[&["bass_db"]]));
        // Every setting can be.
        assert!(s.parts(&as_is).contains(&vec!["fall_ms".to_string()]));
    }

    #[test]
    fn a_shaders_settings_are_held_one_by_one() {
        let mut s = Section::<VisualSettings>::default();
        s.settle(&declared);
        let all = s.parts(&declared);
        for p in [
            vec!["shader"],
            vec!["effects"],
            vec!["values", "bars", "glow"],
            vec!["values", "bars", "bar_count"],
        ] {
            let p: Part = p.into_iter().map(str::to_string).collect();
            assert!(all.contains(&p), "{p:?}");
        }
        let glow = parts(&[&["values", "bars", "glow"]]);
        s.settings
            .values
            .entry("bars".into())
            .or_default()
            .insert("glow".into(), true.into());
        assert_eq!(s.differing(&declared), glow);
        let i = s.save_picked(&glow, &declared);
        assert_eq!(
            s.presets[i].settings,
            object(json!({"values": {"bars": {"glow": true}}}))
        );
        // On another shader's settings, it sets the one it's for.
        s.reset();
        s.settings.shader = "wave".into();
        assert!(s.select(&PresetId::Yours(i), &declared));
        assert_eq!(s.settings.shader, "wave", "it doesn't hold the shader");
        assert_eq!(s.settings.values["bars"]["glow"], true);
        // A setting back at its default is a held setting too. (What differs is only
        // what's in use: Wave, not Bars' glow.)
        let mut off = s.clone();
        off.settings.values.clear();
        assert!(off.edited(&declared));
        assert_eq!(off.differing(&declared), parts(&[&["shader"]]));
    }

    #[test]
    fn shortcuts_are_held_one_by_one() {
        let mut s = Section::<ControlSettings>::default();
        s.settle(&as_is);
        let first = Action::ALL[0];
        let part = vec!["shortcuts".to_string(), first.id().to_string()];
        assert!(s.parts(&as_is).contains(&part));
        assert_eq!(s.parts(&as_is).len(), Action::ALL.len() + 4);
        let key = super::super::Combo::parse("ctrl+k").unwrap();
        s.settings.shortcuts.give(first, vec![key]);
        assert_eq!(s.differing(&as_is), [part.clone()].into());
        let i = s.save_picked(&[part].into(), &as_is);
        s.reset();
        assert!(s.select(&PresetId::Yours(i), &as_is));
        assert_eq!(s.settings.shortcuts.saved(first), ["ctrl+k"]);
        // And back: what's at its default isn't kept as changed.
        assert!(s.select(&PresetId::BuiltIn("Standard".into()), &as_is));
        assert_eq!(s.settings, ControlSettings::default());
    }

    #[test]
    fn the_preset_in_use_follows_moves_and_deletes() {
        let mut s = Section::<TuningSettings>::default();
        for n in [10, 20, 30] {
            s.settings.sensitivity = n;
            s.save_new();
        }
        s.rename(2, "Third");
        assert_eq!(s.shift(2, -1), 1);
        assert_eq!(s.selected_name(), "Third");
        assert_eq!(s.shift(0, -1), 0, "already first");
        s.remove(0);
        assert_eq!(s.selected_name(), "Third");
        // Without its preset, the settings belong to one they match…
        s.settings.sensitivity = 20;
        s.remove(0);
        s.settle(&as_is);
        assert_eq!(s.selected, Some(PresetId::Yours(0)));
        // …or are an edited version of the default one.
        s.remove(0);
        s.settle(&as_is);
        assert_eq!(s.selected_name(), "Balanced");
        assert!(s.edited(&as_is));
    }

    #[test]
    fn names_are_tidy_and_unique() {
        let mut s = Section::<TuningSettings>::default();
        s.save_new();
        s.save_new();
        s.rename(1, "  Night drive  ");
        s.finish_rename(1);
        assert_eq!(s.presets[1].name, "Night drive");
        s.rename(1, "   ");
        s.finish_rename(1);
        assert_eq!(s.presets[1].name, "Preset 2");
        s.rename(0, &"x".repeat(80));
        assert_eq!(s.presets[0].name.len(), 40);
        // Each is a file's name too: one of a kind, whatever the case, and without
        // what file names can't have.
        s.rename(0, "Night");
        s.finish_rename(0);
        s.rename(1, "NIGHT");
        s.finish_rename(1);
        assert_eq!(s.presets[1].name, "NIGHT 2");
        assert_eq!(tidy_name("AC/DC: live?", "Preset", &[]), "AC-DC- live-");
        assert_eq!(tidy_name("Late. ", "Preset", &[]), "Late");
        assert_eq!(tidy_name("con", "Preset", &[]), "con-");
    }

    #[test]
    fn shader_presets_leave_other_shaders_alone() {
        let mut s = Section::<VisualSettings>::default();
        let set = |s: &mut Section<VisualSettings>, shader: &str, id: &str, v: Value| {
            s.settings
                .values
                .entry(shader.into())
                .or_default()
                .insert(id.into(), v);
        };
        set(&mut s, "wave", "bar_width", 4.into());
        set(&mut s, "bars", "bar_count", 20.into());
        s.save_new();
        assert!(
            s.presets[0].settings["values"].get("wave").is_none(),
            "a preset only stores the shader it's for"
        );
        // A built-in without values puts its shader back to the defaults.
        assert!(s.select(&PresetId::BuiltIn("Classic".into()), &declared));
        assert!(!s.settings.values.contains_key("bars"));
        assert!(s.settings.values.contains_key("wave"));
        // Changing a shader that isn't picked isn't an edit.
        set(&mut s, "radial", "bar_count", 60.into());
        assert!(!s.edited(&declared));
    }

    #[test]
    fn effects_are_part_of_a_preset() {
        let mut s = Section::<VisualSettings>::default();
        s.settle(&declared);
        let effect = |name: &str, on| ShaderEffect {
            name: name.into(),
            on,
        };
        // Adding one, turning it off or moving it is an edit.
        s.settings.effects = vec![effect("embers", true), effect("chromatic", false)];
        assert!(s.edited(&declared));
        let set = |s: &mut Section<VisualSettings>, name: &str, v: i32| {
            s.settings
                .values
                .entry(name.into())
                .or_default()
                .insert("amount".into(), v.into());
        };
        set(&mut s, "embers", 80);
        set(&mut s, "particles", 10);
        s.save_new();
        let preset = &s.presets[0].settings;
        assert_eq!(
            preset["effects"],
            serde_json::to_value(&s.settings.effects).unwrap()
        );
        assert!(preset["values"].get("embers").is_some());
        assert!(preset["values"].get("particles").is_none(), "not in use");
        s.settings.effects.swap(0, 1);
        assert!(s.edited(&declared));

        // A built-in has none; going back brings them back, with their settings.
        assert!(s.select(&PresetId::BuiltIn("Classic".into()), &declared));
        assert!(s.settings.effects.is_empty());
        set(&mut s, "embers", 20);
        assert!(s.select(&PresetId::Yours(0), &declared));
        assert_eq!(s.settings.effects[0], effect("embers", true));
        assert_eq!(s.settings.values["embers"]["amount"], 80);
        assert!(s.settings.values.contains_key("particles"), "left alone");
    }

    #[test]
    fn always_on_top_is_not_part_of_a_preset() {
        let mut s = Section::<GeneralSettings>::default();
        s.settle(&as_is);
        s.settings.always_on_top = true;
        assert!(!s.edited(&as_is));
        assert!(!s.parts(&as_is).contains(&vec!["always_on_top".to_string()]));
        assert!(s.select(&PresetId::BuiltIn("Battery saver".into()), &as_is));
        assert!(s.settings.always_on_top);
        assert_eq!(s.settings.frame_rate, FrameRate::Fps30);
        s.save_new();
        assert!(!s.presets[0].settings.contains_key("always_on_top"));
    }

    #[test]
    fn groups_hold_what_was_changed_on_top_of_their_presets() {
        let mut s = Sections::default();
        s.settle(&as_is);
        let ember = PresetId::BuiltIn("Ember".into());
        assert!(s.colors.select(&ember, &as_is));
        s.colors.accent = Accent::Mint;
        let i = s.new_group(&[SectionId::Colors, SectionId::Sound], &as_is);
        let g = &s.groups[i];
        assert_eq!(g.presets[&SectionId::Colors].preset, ember);
        assert_eq!(
            g.presets[&SectionId::Colors].changes,
            object(json!({"accent": "mint"}))
        );
        assert!(g.presets[&SectionId::Sound].changes.is_empty());
        assert!(s.group_in_use(i, &as_is));
        // Loading it: the preset, then the changes.
        s.colors.reset();
        s.sound.sensitivity = 5;
        assert!(!s.group_in_use(i, &as_is));
        assert!(s.select_group(i, &as_is));
        assert_eq!(s.colors.palette, Palette::Ember);
        assert_eq!(s.colors.accent, Accent::Mint);
        assert_eq!(s.sound.settings, TuningSettings::default());
        assert!(s.group_in_use(i, &as_is));
        assert!(s.colors.edited(&as_is), "an edited Ember");
        // Another preset in it: as it is.
        s.set_in_group(
            i,
            SectionId::Colors,
            Some(PresetId::BuiltIn("Silver".into())),
        );
        assert!(s.groups[i].presets[&SectionId::Colors].changes.is_empty());
    }

    #[test]
    fn the_settings_file_names_presets_and_their_files_bring_them() {
        let mut s = Sections::default();
        s.settle(&as_is);
        s.sound.sensitivity = 10;
        s.sound.save_new();
        s.sound.presets[0].file = Some(PathBuf::from("sound/Preset 1.usp"));
        s.sound.settings.spread = 70;
        s.sound.save_picked(&parts(&[&["spread"]]), &as_is);
        let g = s.new_group(&[SectionId::Sound], &as_is);
        s.groups[g].file = Some(PathBuf::from("groups/Group 1.ugp"));
        let file = s.sound.presets[0].clone();

        // Those with a file by name, the others whole, and the one in use by name.
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(
            json["sound"]["presets"],
            json!(["Preset 1", {"name": "Preset 2", "settings": {"spread": 70}, "complete": false}])
        );
        assert_eq!(json["sound"]["selected"], json!({"yours": "Preset 2"}));
        assert_eq!(json["groups"], json!(["Group 1"]));

        // Read back, they wait for their files.
        let mut back: Sections = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(back.sound.yours(), ["Preset 2"]);
        let group = Found::Group {
            name: "Group 1".into(),
            presets: [
                (
                    SectionId::Sound,
                    GroupEntry {
                        preset: PresetName::Yours("Preset 2".into()),
                        changes: Partial::new(),
                    },
                ),
                (
                    SectionId::Colors,
                    GroupEntry {
                        preset: PresetName::Yours("Not here".into()),
                        changes: Partial::new(),
                    },
                ),
            ]
            .into(),
            songs: Vec::new(),
            file: "groups/Group 1.ugp".into(),
        };
        let shared = Preset {
            name: "preset 1".into(),
            ..file.clone()
        };
        back.take_files(vec![
            Found::Preset(SectionId::Sound, shared),
            Found::Preset(SectionId::Sound, file),
            group,
        ]);
        // In their order, then the others; a name that's taken gets a number.
        assert_eq!(back.sound.yours(), ["Preset 1", "Preset 2", "preset 1 2"]);
        assert_eq!(back.sound.selected, Some(PresetId::Yours(1)));
        let g = &back.groups[0];
        assert_eq!(g.presets[&SectionId::Sound].preset, PresetId::Yours(1));
        assert!(!g.presets.contains_key(&SectionId::Colors), "not there");

        // Without their files (the folder was emptied), they're gone.
        let mut empty: Sections = serde_json::from_value(json).unwrap();
        empty.take_files(Vec::new());
        assert_eq!(empty.sound.yours(), ["Preset 2"]);
        assert!(empty.groups.is_empty());
    }

    #[test]
    fn presets_keep_their_order_and_what_points_to_them() {
        // An older file's presets, by name now, one with a name a file can't have.
        let json = json!({
            "sound": {
                "presets": [
                    {"name": "Quiet", "settings": {"sensitivity": 90}},
                    {"name": "Night/Day", "settings": {"sensitivity": 20}}
                ],
                "selected": {"yours": "Night/Day"}
            },
            "groups": [{"name": "Evening", "presets": {"sound": {"yours": "Night/Day"}}}]
        });
        let mut s: Sections = serde_json::from_value(json).unwrap();
        // Read once with the folder, then again (when it's migrated): the same.
        s.take_files(Vec::new());
        s.take_files(Vec::new());
        assert_eq!(s.sound.yours(), ["Quiet", "Night-Day"]);
        assert_eq!(s.sound.selected, Some(PresetId::Yours(1)));
        assert_eq!(
            s.groups[0].presets[&SectionId::Sound].preset,
            PresetId::Yours(1)
        );
        // A file brought in later goes after them, and nothing moves.
        let shared = Preset {
            name: "Another".into(),
            ..Preset::default()
        };
        s.take_files(vec![Found::Preset(SectionId::Sound, shared)]);
        assert_eq!(s.sound.yours(), ["Quiet", "Night-Day", "Another"]);
        assert_eq!(s.sound.selected, Some(PresetId::Yours(1)));
        assert_eq!(
            s.groups[0].presets[&SectionId::Sound].preset,
            PresetId::Yours(1)
        );
    }

    #[test]
    fn cancel_puts_settings_back_and_keeps_presets() {
        let mut s = Sections::default();
        s.settle(&as_is);
        let before = s.clone();
        s.sound.sensitivity = 5;
        s.sound.save_new();
        s.colors.accent = Accent::Rose;
        s.restore(&before);
        s.settle(&as_is);
        assert_eq!(s.sound.settings, TuningSettings::default());
        assert_eq!(s.colors.settings, ColorSettings::default());
        assert_eq!(s.sound.yours(), ["Preset 1"]);
        assert_eq!(s.sound.selected_name(), "Balanced");
    }
}
