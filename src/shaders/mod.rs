//! Shaders: the built-in visualizers and backgrounds, and your own `.wgsl` files
//! in `~/.config/undavi/shaders/` (and the folders in it). See `docs/shaders.md`.
//!
//! A file defines one of
//!
//! - `fn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32>`: a visualizer, picked
//!   under Visualizer → Style (Bars, Radial and Wave are written this way too);
//! - `fn scene(uv: vec2<f32>, t: f32) -> vec3<f32>`: a background, picked under
//!   Background → Style (Solid, Album art and Ambient too);
//! - `fn warp(q: vec2<f32>, t: f32) -> vec2<f32>`: an animation for the Album art
//!   and Ambient backgrounds, offered next to Liquid, Warp and Spiral;
//! - `fn effect(uv: vec2<f32>, t: f32) -> vec4<f32>`: an effect over the visualizer or
//!   the background, which changes what's been drawn there (`effect.wgsl`). Any
//!   number of them, in order, under Visualizer or Background → Shader effects.
//!
//! Its `// @setting` lines declare its settings (`settings.rs`). The file goes in
//! front of the prelude it builds on (`visualizer.wgsl` or `scene.wgsl` in
//! `assets/shaders/`, after `common.wgsl`; an effect's is prepared for both), then its
//! generated `settings` struct and the hooks calling into it. Everything is checked with naga before
//! it reaches the GPU, so a mistake shows as a message with its line instead of a
//! crash. Files are re-read when they change.

use settings::Decls;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime};

pub mod settings;

/// Math helpers and noise shared by every prelude.
const COMMON: &str = include_str!("../../assets/shaders/common.wgsl");
/// The prelude for backgrounds.
const SCENE: &str = include_str!("../../assets/shaders/scene.wgsl");
/// The prelude for visualizers.
const VISUALIZER: &str = include_str!("../../assets/shaders/visualizer.wgsl");
/// What effects get besides their place's prelude.
const EFFECT: &str = include_str!("../../assets/shaders/effect.wgsl");

/// Where each prelude puts the `settings` uniform.
const SCENE_SETTINGS_BINDING: u32 = 5;
const VISUALIZER_SETTINGS_BINDING: u32 = 3;
/// Where an effect gets what's been drawn so far.
pub const SCENE_IMAGE_BINDING: u32 = 6;
pub const VISUALIZER_IMAGE_BINDING: u32 = 4;

const NO_WARP: &str = "fn undavi_custom_warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q; }";
const CALL_WARP: &str =
    "fn undavi_custom_warp(q: vec2<f32>, t: f32) -> vec2<f32> { return warp(q, t); }";
const CALL_SCENE: &str =
    "fn undavi_custom_scene(uv: vec2<f32>, t: f32) -> vec3<f32> { return scene(uv, t); }";
const CALL_VISUALIZER: &str =
    "fn undavi_custom_visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> { return visualizer(uv, t); }";

/// An effect over the visualizer: what the prelude's own entry point calls (unused),
/// and the entry point that runs the effect. The result goes into a texture with
/// premultiplied colors.
const VISUALIZER_EFFECT: &str = "\
fn undavi_custom_visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> { return image(uv); }
@fragment
fn undavi_fs_effect(in: UndaviFullOut) -> @location(0) vec4<f32> {
    let c = effect(in.uv, undavi_v.size.z);
    let a = clamp(c.a, 0.0, 1.0);
    return vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a);
}
";
/// The same over the background, which stays opaque.
const SCENE_EFFECT: &str = "\
fn undavi_custom_scene(uv: vec2<f32>, t: f32) -> vec3<f32> { return image(uv).rgb; }
@fragment
fn undavi_fs_effect(in: UndaviVOut) -> @location(0) vec4<f32> {
    undavi_slot = undavi_u.fade.y;
    let c = effect(in.uv, undavi_u.size.z);
    return vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
";

/// Built-in shader names (a file can't take them).
pub const BARS: &str = "bars";
pub const RADIAL: &str = "radial";
pub const WAVE: &str = "wave";
pub const SOLID: &str = "solid";
pub const ALBUM_ART: &str = "album-art";
pub const AMBIENT: &str = "ambient";

/// One of Undavi's own shaders.
pub struct Builtin {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub source: &'static str,
}

/// The built-in visualizers, then backgrounds, in the order they're listed.
pub const BUILTINS: [Builtin; 6] = [
    Builtin {
        name: BARS,
        label: "Bars",
        kind: Kind::Visualizer,
        source: include_str!("../../assets/shaders/visualizers/bars.wgsl"),
    },
    Builtin {
        name: RADIAL,
        label: "Radial",
        kind: Kind::Visualizer,
        source: include_str!("../../assets/shaders/visualizers/radial.wgsl"),
    },
    Builtin {
        name: WAVE,
        label: "Wave",
        kind: Kind::Visualizer,
        source: include_str!("../../assets/shaders/visualizers/wave.wgsl"),
    },
    Builtin {
        name: SOLID,
        label: "Solid",
        kind: Kind::Scene,
        source: include_str!("../../assets/shaders/backgrounds/solid.wgsl"),
    },
    Builtin {
        name: ALBUM_ART,
        label: "Album art",
        kind: Kind::Scene,
        source: include_str!("../../assets/shaders/backgrounds/album-art.wgsl"),
    },
    Builtin {
        name: AMBIENT,
        label: "Ambient",
        kind: Kind::Scene,
        source: include_str!("../../assets/shaders/backgrounds/ambient.wgsl"),
    },
];

pub fn builtin(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.name == name)
}

/// The examples put in a new shaders folder.
pub const EXAMPLES: [(&str, &str); 8] = [
    (
        "kaleidoscope.wgsl",
        include_str!("../../assets/shaders/examples/kaleidoscope.wgsl"),
    ),
    (
        "ripple.wgsl",
        include_str!("../../assets/shaders/examples/ripple.wgsl"),
    ),
    (
        "plasma.wgsl",
        include_str!("../../assets/shaders/examples/plasma.wgsl"),
    ),
    (
        "led-meter.wgsl",
        include_str!("../../assets/shaders/examples/led-meter.wgsl"),
    ),
    (
        "orbit.wgsl",
        include_str!("../../assets/shaders/examples/orbit.wgsl"),
    ),
    (
        "particles.wgsl",
        include_str!("../../assets/shaders/examples/particles.wgsl"),
    ),
    (
        "embers.wgsl",
        include_str!("../../assets/shaders/examples/embers.wgsl"),
    ),
    (
        "chromatic.wgsl",
        include_str!("../../assets/shaders/examples/chromatic.wgsl"),
    ),
];

/// How often the folder is checked for new or changed files.
const RESCAN: Duration = Duration::from_secs(1);

/// What a shader is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An animation for Album art and Ambient (`fn warp`).
    Warp,
    /// A background (`fn scene`).
    Scene,
    /// A visualizer (`fn visualizer`).
    Visualizer,
    /// An effect over the visualizer or the background (`fn effect`).
    Effect,
}

impl Kind {
    /// Background shaders (scenes, and the warps they offer).
    pub fn is_background(self) -> bool {
        matches!(self, Kind::Scene | Kind::Warp)
    }
}

/// A complete shader for the GPU. The id changes whenever the source does, so
/// the GPU side knows when to build a new pipeline.
#[derive(Clone, Debug)]
pub struct Compiled {
    pub id: u64,
    pub source: Arc<str>,
}

impl Compiled {
    fn new(source: String) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            source: source.into(),
        }
    }
}

/// A shader ready to use: its settings and its GPU source.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub decls: Decls,
    pub compiled: Compiled,
}

/// The full source: the file first (so error line numbers match it; a warp
/// before the background it animates), then common.wgsl, the prelude, the
/// `settings` struct and the hooks.
fn compose(code: &str, kind: Kind, decls: &Decls, warp: Option<&str>) -> String {
    match kind {
        Kind::Visualizer => format!(
            "{code}\n{COMMON}\n{VISUALIZER}\n{}\n{CALL_VISUALIZER}\n",
            decls.wgsl(VISUALIZER_SETTINGS_BINDING)
        ),
        Kind::Scene | Kind::Warp => {
            let hook = if warp.is_some() { CALL_WARP } else { NO_WARP };
            format!(
                "{}{code}\n{COMMON}\n{SCENE}\n{}\n{hook}\n{CALL_SCENE}\n",
                warp.map_or(String::new(), |w| format!("{w}\n")),
                decls.wgsl(SCENE_SETTINGS_BINDING)
            )
        }
        // (See `compose_effect`.)
        Kind::Effect => compose_effect(code, false, decls),
    }
}

/// An effect's full source, for the background or the visualizer: the file, then
/// that place's prelude, what effects get, its `settings` and the hooks.
fn compose_effect(code: &str, background: bool, decls: &Decls) -> String {
    let (prelude, settings, image, hooks) = if background {
        (
            format!("{SCENE}\n{NO_WARP}"),
            SCENE_SETTINGS_BINDING,
            SCENE_IMAGE_BINDING,
            SCENE_EFFECT,
        )
    } else {
        (
            VISUALIZER.to_string(),
            VISUALIZER_SETTINGS_BINDING,
            VISUALIZER_IMAGE_BINDING,
            VISUALIZER_EFFECT,
        )
    };
    format!(
        "{code}\n{COMMON}\n{prelude}\n\
         @group(0) @binding({image}) var undavi_image: texture_2d<f32>;\n\
         {EFFECT}\n{}\n{hooks}",
        decls.wgsl(settings)
    )
}

/// Read an effect's settings, and compose and check it for the background or the
/// visualizer.
pub fn prepare_effect(code: &str, file: &str, background: bool) -> Result<Prepared, String> {
    let decls = settings::parse(code, file)?;
    let source = compose_effect(code, background, &decls);
    validate(&source, file)?;
    Ok(Prepared {
        decls,
        compiled: Compiled::new(source),
    })
}

/// Read a shader's settings, compose it and check it. `kind` is Visualizer or
/// Scene (or Effect, for the visualizer: see [`prepare_effect`]); `warp` is a custom
/// warp (code and file name) for a background to offer.
pub fn prepare(
    code: &str,
    file: &str,
    kind: Kind,
    warp: Option<(&str, &str)>,
) -> Result<Prepared, String> {
    let mut decls = settings::parse(code, file)?;
    if let Some((warp_code, warp_file)) = warp {
        let mut extra = settings::parse(warp_code, warp_file)?;
        // A warp's settings go under its own heading unless it names one.
        let heading = warp_file.trim_end_matches(".wgsl").to_string();
        for d in &mut extra.items {
            d.section.get_or_insert_with(|| heading.clone());
        }
        decls = decls.merged(&extra, warp_file)?;
    }
    let source = compose(code, kind, &decls, warp.map(|(c, _)| c));
    validate(&source, warp.map_or(file, |(_, f)| f))?;
    Ok(Prepared {
        decls,
        compiled: Compiled::new(source),
    })
}

/// The built-ins, prepared once.
static BUILTIN_PREPARED: LazyLock<Vec<Result<Prepared, String>>> = LazyLock::new(|| {
    BUILTINS
        .iter()
        .map(|b| prepare(b.source, &format!("{}.wgsl", b.name), b.kind, None))
        .collect()
});

fn without_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("//") {
            rest = after.find('\n').map_or("", |i| &after[i..]);
        } else if let Some(after) = rest.strip_prefix("/*") {
            rest = after.find("*/").map_or("", |i| &after[i + 2..]);
            out.push(' ');
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn defines(src: &str, name: &str) -> bool {
    let words: Vec<&str> = src
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).any(|w| w[0] == "fn" && w[1] == name)
}

/// Which kind of shader `src` is, from the function it defines.
pub fn kind_of(src: &str) -> Result<Kind, String> {
    let code = without_comments(src);
    let found: Vec<Kind> = [
        ("warp", Kind::Warp),
        ("scene", Kind::Scene),
        ("visualizer", Kind::Visualizer),
        ("effect", Kind::Effect),
    ]
    .into_iter()
    .filter(|(name, _)| defines(&code, name))
    .map(|(_, kind)| kind)
    .collect();
    match found.as_slice() {
        [kind] => Ok(*kind),
        [] => Err(
            "It needs a `fn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32>`, a \
             `fn scene(uv: vec2<f32>, t: f32) -> vec3<f32>`, a \
             `fn warp(q: vec2<f32>, t: f32) -> vec2<f32>` or a \
             `fn effect(uv: vec2<f32>, t: f32) -> vec4<f32>`."
                .into(),
        ),
        _ => Err(
            "It defines more than one of `warp`, `scene`, `visualizer` and `effect`; keep one."
                .into(),
        ),
    }
}

/// Check a composed shader the way the GPU will (naga, which wgpu uses).
/// Errors point at the line and column in `file`.
pub fn validate(source: &str, file: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|e| e.emit_to_string_with_path(source, file))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .map(drop)
    .map_err(|e| e.emit_to_string_with_path(source, file))
}

/// A shader: built in, or a file.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The file name without `.wgsl` (or a built-in's name). A file whose name another has
    /// (see [`named_files`]) goes by where it is in the folder: `effects/glow`.
    pub name: String,
    /// What the settings show ("Bars", or the file name).
    pub label: String,
    pub builtin: bool,
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    /// What it is, when that's clear from the file.
    pub kind: Option<Kind>,
    /// The file's code (for building a background with it as the animation).
    code: Option<Arc<str>>,
    /// The shader, or why it can't be used. A warp's is Album art with it; an
    /// effect's is the one for the visualizer.
    pub state: Result<Prepared, String>,
    /// An effect's for the background.
    background: Option<Result<Prepared, String>>,
    /// The one place an effect is for (its `@for` line).
    pub only: Option<settings::Over>,
}

impl Entry {
    /// A file's, read and checked. One whose name another file has goes by where it
    /// is, with that as its error.
    fn load(file: File) -> Self {
        let mut entry = Self {
            label: file.name.clone(),
            name: file.name,
            builtin: false,
            path: Some(file.path),
            modified: file.modified,
            kind: None,
            code: None,
            state: Err(String::new()),
            background: None,
            only: None,
        };
        entry.state = entry.read(&file.shown);
        if let Some(e) = file.clash {
            entry.background = entry.background.map(|_| Err(e.clone()));
            entry.state = Err(e);
        }
        entry
    }

    /// Read its file and check it (`file`: where it is in the folder, for messages),
    /// keeping what's found on the way: its kind (whenever the file says which
    /// function it defines, even if it doesn't compile), its code, and for an effect,
    /// its `@for` and the shader for the background. Returns the shader (an effect's
    /// for the visualizer; a warp's is Album art with it), or why it can't be used.
    fn read(&mut self, file: &str) -> Result<Prepared, String> {
        let path = self.path.as_deref().ok_or("It's built in.")?;
        let code = std::fs::read_to_string(path).map_err(|e| format!("Couldn't read it: {e}."))?;
        self.code = Some(code.as_str().into());
        let kind = kind_of(&code)?;
        self.kind = Some(kind);
        if builtin(&self.name).is_some() {
            let name = &self.name;
            return Err(format!(
                "\"{name}\" is the name of a built-in; rename the file to use it."
            ));
        }
        // (A mistake in the `@` lines shows when it's prepared.)
        let only = settings::parse(&code, file).ok().and_then(|d| d.only);
        if only.is_some() && kind != Kind::Effect {
            return Err(format!(
                "{file}: `@for` is for effects (`fn effect`); leave it out here."
            ));
        }
        match kind {
            Kind::Warp => {
                let base = builtin(ALBUM_ART).map_or("", |b| b.source);
                prepare(base, "album-art.wgsl", Kind::Scene, Some((&code, file)))
            }
            Kind::Effect => {
                self.only = only;
                let over = |background: bool| match only {
                    Some(o) if o.is_background() != background => Err(format!(
                        "{file} is only for the {}: its `@for` line says so.",
                        o.name()
                    )),
                    _ => prepare_effect(&code, file, background),
                };
                self.background = Some(over(true));
                over(false)
            }
            kind => prepare(&code, file, kind, None),
        }
    }

    /// Whether it belongs in the background styles (`true`) or the visualizer ones.
    /// Files of unknown kind show in both, with their error; warps show in the
    /// background list (they're picked inside Album art and Ambient); effects in
    /// neither (they have lists of their own).
    pub fn fits(&self, background: bool) -> bool {
        self.kind
            .is_none_or(|k| k != Kind::Effect && k.is_background() == background)
    }

    /// Whether it's an effect to offer over the background (or the visualizer): where
    /// its `@for` line says, and without one, where it works. One that works nowhere
    /// is offered in both, so its error can be seen.
    pub fn offered(&self, background: bool) -> bool {
        if self.kind != Some(Kind::Effect) {
            return false;
        }
        if let Some(only) = self.only {
            return only.is_background() == background;
        }
        let works = |b| self.effect(b).is_some_and(Result::is_ok);
        works(background) || !works(!background)
    }

    /// An effect, for the background or the visualizer, or why it can't be used
    /// there. `None` for anything else.
    pub fn effect(&self, background: bool) -> Option<&Result<Prepared, String>> {
        if self.kind != Some(Kind::Effect) {
            return None;
        }
        if background {
            self.background.as_ref()
        } else {
            Some(&self.state)
        }
    }
}

/// A background with a custom warp as its animation, prepared once per pair
/// of file versions.
struct Combo {
    ids: (u64, u64),
    state: Result<Prepared, String>,
}

/// Every shader: the built-ins, then the shaders folder (re-read as files
/// appear, change or go).
pub struct Library {
    dir: Option<PathBuf>,
    pub entries: Vec<Entry>,
    last_scan: Option<Instant>,
    /// Bring new examples into the folder (once per run), for the user's folder.
    examples_due: bool,
    combos: HashMap<(String, String), Combo>,
}

impl Default for Library {
    fn default() -> Self {
        Self::new(None)
    }
}

/// `~/.config/undavi/shaders` (next to the settings file).
pub fn folder() -> Option<PathBuf> {
    crate::settings::config_path().and_then(|p| p.parent().map(|d| d.join("shaders")))
}

fn builtin_entries() -> Vec<Entry> {
    BUILTINS
        .iter()
        .zip(BUILTIN_PREPARED.iter())
        .map(|(b, state)| Entry {
            name: b.name.to_string(),
            label: b.label.to_string(),
            builtin: true,
            path: None,
            modified: None,
            kind: Some(b.kind),
            code: Some(b.source.into()),
            state: state.clone(),
            background: None,
            only: None,
        })
        .collect()
}

impl Library {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            entries: builtin_entries(),
            last_scan: None,
            examples_due: false,
            combos: HashMap::new(),
        }
    }

    /// The user's shaders folder. Once the folder exists, examples added in
    /// newer versions of Undavi appear in it too (see [`install_examples`]).
    pub fn user() -> Self {
        Self {
            examples_due: true,
            ..Self::new(folder())
        }
    }

    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// A usable shader of `kind` by name.
    pub fn prepared(&self, name: &str, kind: Kind) -> Option<&Prepared> {
        self.get(name)
            .filter(|e| e.kind == Some(kind))
            .and_then(|e| e.state.as_ref().ok())
    }

    /// The code of one of the user's shaders (a file), by name.
    pub fn code_of(&self, name: &str) -> Option<String> {
        let file = self.entries.iter().find(|e| !e.builtin && e.name == name)?;
        file.code.as_deref().map(str::to_string)
    }

    /// Every effect file, working or not, by name.
    pub fn effects(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.kind == Some(Kind::Effect))
    }

    /// Effect `name`, for the background or the visualizer, or why it can't be used
    /// there; `None` if there's no such effect.
    pub fn effect(&self, name: &str, background: bool) -> Option<&Result<Prepared, String>> {
        self.get(name)?.effect(background)
    }

    /// The custom warps that work, for the backgrounds that offer them.
    pub fn warps(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.kind == Some(Kind::Warp) && e.state.is_ok())
            .map(|e| e.name.clone())
            .collect()
    }

    /// Background `name` with custom warp `warp` as its animation: prepared the
    /// first time it's asked for (and again when either file changes).
    pub fn with_warp(&mut self, name: &str, warp: &str) -> Option<&Result<Prepared, String>> {
        let base = self.get(name)?;
        let w = self.get(warp).filter(|e| e.kind == Some(Kind::Warp))?;
        let ids = (
            base.state.as_ref().map_or(0, |p| p.compiled.id),
            w.state.as_ref().map_or(0, |p| p.compiled.id),
        );
        let key = (name.to_string(), warp.to_string());
        if self.combos.get(&key).is_none_or(|c| c.ids != ids) {
            let state = match (&base.code, &w.code) {
                (Some(code), Some(warp_code)) => prepare(
                    code,
                    &format!("{name}.wgsl"),
                    Kind::Scene,
                    Some((warp_code, &format!("{warp}.wgsl"))),
                ),
                _ => Err("This shader can't be read.".into()),
            };
            self.combos.insert(key.clone(), Combo { ids, state });
        }
        self.combos.get(&key).map(|c| &c.state)
    }

    /// Look for new, changed or removed files (at most once a second). Returns
    /// whether anything changed.
    pub fn refresh(&mut self, now: Instant) -> bool {
        if self
            .last_scan
            .is_some_and(|t| now.saturating_duration_since(t) < RESCAN)
        {
            return false;
        }
        self.refresh_now(now)
    }

    /// Look at the folder now (something was just put in it), whenever it was last
    /// looked at. Returns whether anything changed.
    pub fn refresh_now(&mut self, now: Instant) -> bool {
        self.last_scan = Some(now);
        self.rescan()
    }

    fn rescan(&mut self) -> bool {
        let Some(dir) = &self.dir else {
            return false;
        };
        if self.examples_due && dir.is_dir() {
            self.examples_due = false;
            if let Err(e) = install_examples(dir) {
                eprintln!("undavi: couldn't add the example shaders: {e}");
            }
        }
        let files = named_files(dir);
        let old_files: Vec<&Entry> = self.entries.iter().filter(|e| !e.builtin).collect();
        let mut changed = files.len() != old_files.len();
        let mut entries = builtin_entries();
        for f in files {
            let same = |e: &&&Entry| e.path.as_ref() == Some(&f.path) && e.name == f.name;
            // (One whose name is another's says which, and that can change by itself.)
            let as_was = |old: &Entry| {
                old.modified == f.modified
                    && (f.clash.is_none() || old.state.as_ref().err() == f.clash.as_ref())
            };
            match old_files.iter().find(same) {
                Some(old) if as_was(old) => entries.push((*old).clone()),
                _ => {
                    changed = true;
                    entries.push(Entry::load(f));
                }
            }
        }
        self.entries = entries;
        changed
    }
}

/// A shader file in the folder.
struct File {
    /// Its name without `.wgsl`; for one whose name another file has, where it is in the
    /// folder (`effects/glow`), which no name can be.
    name: String,
    /// Where it is in the folder (`effects/glow.wgsl`), for messages.
    shown: String,
    /// Why it isn't used, when another file with its name is.
    clash: Option<String>,
    path: PathBuf,
    modified: Option<SystemTime>,
}

/// The `.wgsl` files in the shaders folder and the folders in it, by name. Each name
/// is one file's: the one nearest the top of the folder (then the first by where it
/// is) has it.
fn named_files(dir: &Path) -> Vec<File> {
    let mut files: Vec<File> = crate::folders::files(dir, &["wgsl"])
        .into_iter()
        .filter_map(|(path, modified)| {
            let name = path.file_stem()?.to_string_lossy().into_owned();
            let inside = path.strip_prefix(dir).unwrap_or(&path);
            let shown = (inside.iter())
                .map(|part| part.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            Some(File {
                name,
                shown,
                clash: None,
                path,
                modified,
            })
        })
        .collect();
    files.sort_by_cached_key(|f| (f.shown.matches('/').count(), f.shown.clone()));
    let mut used: HashMap<String, String> = HashMap::new();
    for f in &mut files {
        match used.get(&f.name) {
            Some(other) => {
                f.clash = Some(format!(
                    "{} has the same name as {other}, which is the one used: rename one of \
                     them to use this one.",
                    f.shown
                ));
                f.name = f.shown.trim_end_matches(".wgsl").to_string();
            }
            None => {
                used.insert(f.name.clone(), f.shown.clone());
            }
        }
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

/// Create the shaders folder (with the examples, if it has no shaders yet) and
/// return it.
pub fn prepare_folder() -> Result<PathBuf, String> {
    let dir = folder().ok_or("there's no config folder")?;
    // Tests never write to the user's config.
    if cfg!(test) {
        return Ok(dir);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    install_examples(&dir)?;
    Ok(dir)
}

/// Copy built-in shader `name` into the shaders folder (as `<name>-copy.wgsl`,
/// or `-copy-2`, … if taken), to start a shader of your own from it. Returns the
/// new file.
pub fn copy_builtin(name: &str) -> Result<PathBuf, String> {
    let b = builtin(name).ok_or_else(|| format!("{name} isn't a built-in shader"))?;
    let dir = prepare_folder()?;
    let copy = crate::folders::numbered(&format!("{name}-copy"), "-", |n| {
        !dir.join(format!("{n}.wgsl")).exists()
    });
    let free = dir.join(format!("{copy}.wgsl"));
    // Tests never write to the user's config.
    if !cfg!(test) {
        std::fs::write(&free, b.source).map_err(|e| format!("{}: {e}", free.display()))?;
    }
    Ok(free)
}

/// Which examples a folder has already been given, one file name per line.
const EXAMPLES_RECORD: &str = ".examples";

/// Put the examples this folder hasn't had yet into it, and note them in
/// [`EXAMPLES_RECORD`]. So a newer version's examples arrive in an existing
/// folder, while an example you deleted (or changed) is left as you left it.
/// Returns the files written.
pub fn install_examples(dir: &Path) -> Result<Vec<&'static str>, String> {
    let record = dir.join(EXAMPLES_RECORD);
    let mut had: Vec<String> = std::fs::read_to_string(&record)
        .map(|s| s.lines().map(str::to_string).collect())
        .unwrap_or_default();
    let mut written = Vec::new();
    for (name, code) in EXAMPLES {
        if had.iter().any(|h| h == name) {
            continue;
        }
        // A folder from before the record: keep what's there.
        let path = dir.join(name);
        if !path.exists() {
            std::fs::write(&path, code).map_err(|e| format!("{name}: {e}"))?;
            written.push(name);
        }
        had.push(name.to_string());
    }
    if !written.is_empty() || !record.exists() {
        std::fs::write(&record, had.join("\n") + "\n")
            .map_err(|e| format!("{}: {e}", record.display()))?;
    }
    Ok(written)
}

// ---------------------------------------------------------------------------
// Audio for the shaders

/// Spectrum bands handed to shaders.
pub const BANDS: usize = 16;
/// Their range, in Hz.
const BAND_RANGE: (f32, f32) = (30.0, 16_000.0);

/// The music as shaders see it, all 0..1, eased so it doesn't flicker.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Audio {
    pub bands: [f32; BANDS],
    pub bass: f32,
    pub mids: f32,
    pub treble: f32,
    pub beat: f32,
    pub level: f32,
}

/// 16 log-spaced bands of a spectrum (dBFS per FFT bin), each mapped from
/// `floor..ceiling` dB to 0..1 like the bars' level range.
pub fn bands(
    mags_db: &[f32],
    sample_rate: f32,
    fft_size: usize,
    floor: f32,
    ceiling: f32,
) -> [f32; BANDS] {
    let mut out = [0.0; BANDS];
    if mags_db.is_empty() || fft_size == 0 {
        return out;
    }
    let hz_per_bin = sample_rate / fft_size as f32;
    let last = mags_db.len() - 1;
    let (lo, hi) = (BAND_RANGE.0.ln(), BAND_RANGE.1.ln());
    let span = (ceiling - floor).max(1.0);
    for (i, v) in out.iter_mut().enumerate() {
        let f0 = (lo + (hi - lo) * i as f32 / BANDS as f32).exp();
        let f1 = (lo + (hi - lo) * (i + 1) as f32 / BANDS as f32).exp();
        let k0 = ((f0 / hz_per_bin).round() as usize).min(last);
        let k1 = ((f1 / hz_per_bin).round() as usize).clamp(k0, last);
        let bins = &mags_db[k0..=k1];
        // Average the power, not the dB values.
        let power: f32 =
            bins.iter().map(|db| 10f32.powf(db / 10.0)).sum::<f32>() / bins.len() as f32;
        let db = 10.0 * power.max(1e-12).log10();
        *v = ((db - floor) / span).clamp(0.0, 1.0);
    }
    out
}

impl Audio {
    /// Ease toward this frame's `bands` (quick to rise, slower to fall), and
    /// take the beat pulse and the input level as they are.
    pub fn follow(&mut self, bands: Option<&[f32; BANDS]>, beat: f32, level: f32, dt: f32) {
        let rise = 1.0 - (-dt / 0.03).exp();
        let fall = 1.0 - (-dt / 0.25).exp();
        for (i, v) in self.bands.iter_mut().enumerate() {
            let target = bands.map_or(0.0, |b| b[i]);
            let k = if target > *v { rise } else { fall };
            *v += (target - *v) * k;
        }
        let mean = |r: std::ops::Range<usize>| {
            let n = r.len() as f32;
            self.bands[r].iter().sum::<f32>() / n
        };
        self.bass = mean(0..4);
        self.mids = mean(4..10);
        self.treble = mean(10..BANDS);
        self.beat = beat.clamp(0.0, 1.0);
        self.level = level.clamp(0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prepare a file the way the library does. (An effect for the visualizer; see
    /// `effects_work_where_they_can`.)
    fn check(code: &str, file: &str) -> Result<Prepared, String> {
        match kind_of(code)? {
            Kind::Warp => prepare(
                builtin(ALBUM_ART).unwrap().source,
                "album-art.wgsl",
                Kind::Scene,
                Some((code, file)),
            ),
            kind => prepare(code, file, kind, None),
        }
    }

    fn example(name: &str) -> &'static str {
        EXAMPLES.iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn effects_work_where_they_can() {
        // Only what every place has: both.
        for name in ["particles.wgsl", "chromatic.wgsl"] {
            let code = example(name);
            assert_eq!(kind_of(code), Ok(Kind::Effect));
            for background in [false, true] {
                prepare_effect(code, name, background)
                    .unwrap_or_else(|e| panic!("{name} ({background}): {e}"));
            }
        }
        // The visualizer's own helpers: only there, and the background says why.
        let code = example("embers.wgsl");
        prepare_effect(code, "embers.wgsl", false).unwrap();
        let err = prepare_effect(code, "embers.wgsl", true).unwrap_err();
        assert!(err.contains("spectrum"), "{err}");
        // Each example says where it's for, but Chromatic, which is for both.
        let only = |name| settings::parse(example(name), name).unwrap().only;
        assert_eq!(only("particles.wgsl"), Some(settings::Over::Background));
        assert_eq!(only("embers.wgsl"), Some(settings::Over::Visualizer));
        assert_eq!(only("chromatic.wgsl"), None);

        // What every effect gets, and its settings.
        let p = prepare_effect(example("particles.wgsl"), "particles.wgsl", true).unwrap();
        assert!(p.decls.items.iter().any(|d| d.id == "amount"));
        let plain = "fn effect(uv: vec2<f32>, t: f32) -> vec4<f32> {
            return image(uv + texel()) * (1.0 + beat());
        }";
        for background in [false, true] {
            prepare_effect(plain, "plain.wgsl", background).unwrap();
        }
        // A file can't be two kinds.
        let both = "fn effect(uv: vec2<f32>, t: f32) -> vec4<f32> { return vec4<f32>(0.0); }
            fn warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q; }";
        assert!(kind_of(both).is_err());
    }

    #[test]
    fn effects_have_lists_of_their_own() {
        let dir = std::env::temp_dir().join(format!("undavi effects {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["particles.wgsl", "embers.wgsl", "chromatic.wgsl"] {
            std::fs::write(dir.join(name), example(name)).unwrap();
        }
        let write = |name: &str, code: &str| std::fs::write(dir.join(name), code).unwrap();
        let fx = "fn effect(uv: vec2<f32>, t: f32) -> vec4<f32>";
        // Without `@for`: where it works, or both while it works nowhere.
        write(
            "swell.wgsl",
            &format!("{fx} {{ return image(uv) * swell(); }}"),
        );
        write("typo.wgsl", &format!("{fx} {{ return nope; }}"));
        // With it: there, even with a mistake.
        write(
            "fixme.wgsl",
            &format!("// @for background\n{fx} {{ return nope; }}"),
        );
        // Only effects have places.
        write(
            "lost.wgsl",
            "// @for visualizer\nfn warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q; }",
        );
        let mut lib = Library::new(Some(dir.clone()));
        assert!(lib.rescan());
        let names: Vec<&str> = lib.effects().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["chromatic", "embers", "fixme", "particles", "swell", "typo"]
        );
        for e in lib.effects() {
            assert!(!e.fits(false) && !e.fits(true), "{}: not a style", e.name);
        }
        let offered = |background| -> Vec<&str> {
            let fx = lib.effects().filter(|e| e.offered(background));
            fx.map(|e| e.name.as_str()).collect()
        };
        assert_eq!(offered(false), ["chromatic", "embers", "typo"]);
        assert_eq!(
            offered(true),
            ["chromatic", "fixme", "particles", "swell", "typo"]
        );
        assert!(lib.effect("particles", true).unwrap().is_ok());
        let err = lib
            .effect("particles", false)
            .unwrap()
            .as_ref()
            .unwrap_err();
        assert!(err.contains("only for the background"), "{err}");
        assert!(lib.effect("embers", false).unwrap().is_ok());
        assert!(lib.effect("embers", true).unwrap().is_err());
        assert!(lib.effect("bars", false).is_none());
        assert!(lib.effect("missing", false).is_none());
        let lost = lib.get("lost").unwrap();
        assert!(
            lost.state
                .as_ref()
                .unwrap_err()
                .contains("`@for` is for effects")
        );
        assert!(!lost.offered(false) && !lost.offered(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtin_shaders_are_valid() {
        for (b, state) in BUILTINS.iter().zip(BUILTIN_PREPARED.iter()) {
            let p = state.as_ref().unwrap_or_else(|e| panic!("{}: {e}", b.name));
            assert!(!p.decls.items.is_empty() || b.name == SOLID, "{}", b.name);
        }
        validate(
            include_str!("../../assets/shaders/kawase.wgsl"),
            "kawase.wgsl",
        )
        .unwrap();
        validate(
            include_str!("../../assets/shaders/composite.wgsl"),
            "composite.wgsl",
        )
        .unwrap();
        // The built-in visualizers all declare the settings the app reads.
        for name in [BARS, RADIAL, WAVE] {
            let p = Library::new(None)
                .prepared(name, Kind::Visualizer)
                .cloned()
                .unwrap();
            for id in [
                "bar_count",
                "mirror",
                "split",
                "channel",
                "glow",
                "glow_source",
                "glow_amount",
            ] {
                assert!(p.decls.items.iter().any(|d| d.id == id), "{name}: {id}");
            }
        }
    }

    #[test]
    fn examples_are_valid() {
        for (name, code) in EXAMPLES {
            check(code, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn the_guides_samples_are_valid() {
        let guide = include_str!("../../docs/shaders.md");
        let mut checked = 0;
        for block in guide.split("```wgsl\n").skip(1) {
            let code = block.split("```").next().unwrap_or("");
            // Signatures alone (no body) are just there to read.
            if !code.contains('{') {
                continue;
            }
            check(code, "shaders.md").unwrap_or_else(|e| panic!("{e}\n{code}"));
            checked += 1;
        }
        assert!(checked >= 3, "{checked}");
    }

    #[test]
    fn kinds_come_from_the_function_defined() {
        assert_eq!(
            kind_of("fn warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q; }"),
            Ok(Kind::Warp)
        );
        assert_eq!(
            kind_of(
                "// fn warp(...) is in the comment only\nfn scene(uv: vec2<f32>, t: f32) -> vec3<f32> { return vec3<f32>(uv, 0.0); }"
            ),
            Ok(Kind::Scene)
        );
        assert!(kind_of("fn other() {}").is_err());
        assert!(kind_of("fn warp() {} fn scene() {}").is_err());
        assert_eq!(
            kind_of("fn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> { return vec4<f32>(0.0); }"),
            Ok(Kind::Visualizer)
        );
        // `warping` isn't `warp`.
        assert!(kind_of("fn warping() {}").is_err());
    }

    #[test]
    fn errors_point_at_the_users_line() {
        let code = "// a broken shader\nfn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> {\n    return vec4<f32>(nope);\n}\n";
        let err = check(code, "broken.wgsl").unwrap_err();
        assert!(err.contains("broken.wgsl:3:"), "{err}");
        assert!(err.contains("nope"), "{err}");
        // In a warp too, though it's built into Album art.
        let code = "// a broken warp\nfn warp(q: vec2<f32>, t: f32) -> vec2<f32> {\n    return q * nope;\n}\n";
        let err = check(code, "broken.wgsl").unwrap_err();
        assert!(err.contains("broken.wgsl:3:"), "{err}");
        // A wrong return type is caught too, and so is a bad setting line.
        assert!(
            check(
                "fn scene(uv: vec2<f32>, t: f32) -> vec3<f32> { return uv; }",
                "x.wgsl"
            )
            .is_err()
        );
        let err = check("// @setting n: int(1) = 1 \"N\"\nfn scene(uv: vec2<f32>, t: f32) -> vec3<f32> { return vec3<f32>(0.0); }", "x.wgsl").unwrap_err();
        assert!(err.starts_with("x.wgsl:1:"), "{err}");
    }

    #[test]
    fn settings_reach_the_shader() {
        let code = "// @setting rings: int(1, 12) = 4 \"Rings\"\n\
                    // @setting shape: choice(\"Soft\", \"Hard\") = \"Soft\" \"Edges\"\n\
                    fn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> {\n\
                        let hard = settings.shape == SHAPE_HARD;\n\
                        return vec4<f32>(f32(settings.rings) / 12.0, select(0.0, 1.0, hard), 0.0, 1.0);\n\
                    }";
        let p = check(code, "rings.wgsl").unwrap();
        assert_eq!(p.decls.items.len(), 2);
        // A typo in a setting's name is a compile error at its line.
        let typo = code.replace("settings.rings", "settings.ring");
        assert!(
            check(&typo, "rings.wgsl")
                .unwrap_err()
                .contains("rings.wgsl:5:")
        );
    }

    #[test]
    fn warps_bring_their_settings_into_the_background() {
        let dir = std::env::temp_dir().join(format!("undavi-warps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("wobble.wgsl"),
            "// @setting amount: float(0, 1) = 0.5 \"Amount\"\nfn warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q * (1.0 + settings.amount * 0.1); }",
        )
        .unwrap();
        // Taken names and clashing settings are reported.
        std::fs::write(dir.join("bars.wgsl"), EXAMPLES[4].1).unwrap();
        std::fs::write(
            dir.join("clash.wgsl"),
            "// @setting blur: int(0, 9) = 1 \"Blur\"\nfn warp(q: vec2<f32>, t: f32) -> vec2<f32> { return q; }",
        )
        .unwrap();
        let mut lib = Library::new(Some(dir.clone()));
        lib.rescan();
        assert_eq!(lib.warps(), ["wobble"]);
        let bars = lib
            .entries
            .iter()
            .find(|e| !e.builtin && e.name == "bars")
            .unwrap();
        assert!(bars.state.as_ref().unwrap_err().contains("built-in"));
        assert!(
            lib.get("clash")
                .unwrap()
                .state
                .as_ref()
                .unwrap_err()
                .contains("already a setting")
        );

        let p = lib
            .with_warp(AMBIENT, "wobble")
            .unwrap()
            .as_ref()
            .unwrap()
            .clone();
        let amount = p.decls.items.iter().find(|d| d.id == "amount").unwrap();
        assert_eq!(amount.section.as_deref(), Some("wobble"));
        assert!(
            p.decls.items.iter().any(|d| d.id == "blur"),
            "Ambient's own settings too"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn library_reloads_changed_files() {
        let dir = std::env::temp_dir().join(format!("undavi-shaders-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mine.wgsl");
        let good =
            |body: &str| format!("fn visualizer(uv: vec2<f32>, t: f32) -> vec4<f32> {{ {body} }}");
        std::fs::write(&file, good("return vec4<f32>(1.0);")).unwrap();
        let mut lib = Library::new(Some(dir.clone()));
        assert_eq!(
            lib.entries.len(),
            BUILTINS.len(),
            "the built-ins come first"
        );
        assert!(lib.rescan());
        let first = lib.get("mine").unwrap().state.as_ref().unwrap().compiled.id;
        assert!(!lib.rescan(), "nothing changed");

        // A broken edit shows the error; mtimes can be coarse, so set one.
        std::fs::write(&file, good("return 1;")).unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(lib.rescan());
        assert!(lib.get("mine").unwrap().state.is_err());

        std::fs::write(&file, good("return vec4<f32>(0.5);")).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later + Duration::from_secs(5))
            .unwrap();
        assert!(lib.rescan());
        let second = lib.get("mine").unwrap().state.as_ref().unwrap().compiled.id;
        assert_ne!(first, second);

        std::fs::remove_file(&file).unwrap();
        assert!(lib.rescan());
        assert_eq!(lib.entries.len(), BUILTINS.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shaders_can_be_in_folders_and_a_name_is_one_files() {
        let dir =
            std::env::temp_dir().join(format!("undavi-shader-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |name: &str, code: &str| {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, code).unwrap();
        };
        let fx = "fn effect(uv: vec2<f32>, t: f32) -> vec4<f32> { return image(uv); }";
        write("effects/glow.wgsl", fx);
        write("effects/soft/haze.wgsl", fx);
        write("mine/orbit.wgsl", example("orbit.wgsl"));
        let mut lib = Library::new(Some(dir.clone()));
        assert!(lib.rescan());
        let names: Vec<&str> = lib.effects().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["glow", "haze"]);
        assert!(lib.effect("haze", true).unwrap().is_ok());
        assert!(lib.prepared("orbit", Kind::Visualizer).is_some());

        // The same name higher up: that one's used, and the other says why it isn't.
        write("glow.wgsl", fx);
        assert!(lib.rescan());
        let names: Vec<&str> = lib.effects().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["effects/glow", "glow", "haze"]);
        assert!(lib.effect("glow", false).unwrap().is_ok());
        for background in [false, true] {
            let e = lib.effect("effects/glow", background).unwrap();
            let e = e.as_ref().unwrap_err();
            assert!(
                e.contains("effects/glow.wgsl has the same name as glow.wgsl"),
                "{e}"
            );
        }
        // A third: it says which one is used, as that changes.
        write("more/glow.wgsl", fx);
        assert!(lib.rescan());
        let says = |lib: &Library| {
            let e = lib.get("more/glow").unwrap().state.as_ref().unwrap_err();
            e.split(", which").next().unwrap().to_string()
        };
        assert_eq!(says(&lib), "more/glow.wgsl has the same name as glow.wgsl");
        std::fs::remove_file(dir.join("glow.wgsl")).unwrap();
        assert!(lib.rescan());
        assert!(lib.effect("glow", false).unwrap().is_ok());
        assert!(lib.get("effects/glow").is_none());
        assert_eq!(
            says(&lib),
            "more/glow.wgsl has the same name as effects/glow.wgsl"
        );
        assert!(!lib.rescan(), "and then it stays as it is");
        std::fs::remove_file(dir.join("more/glow.wgsl")).unwrap();
        // Messages say where a file is.
        write(
            "mine/broken.wgsl",
            "fn scene(uv: vec2<f32>, t: f32) -> vec3<f32> { nope }",
        );
        assert!(lib.rescan());
        let e = lib.get("broken").unwrap().state.as_ref().unwrap_err();
        assert!(e.contains("mine/broken.wgsl:1:"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn looking_now_doesnt_hold_off_the_next_look() {
        let dir = std::env::temp_dir().join(format!("undavi-look-now-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut lib = Library::new(Some(dir.clone()));
        let now = Instant::now();
        assert!(!lib.refresh_now(now));
        assert!(!lib.refresh(now), "once a second at most");
        std::fs::write(dir.join("mine.wgsl"), example("plasma.wgsl")).unwrap();
        assert!(lib.refresh(now + RESCAN), "a second later, it looks again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_examples_arrive_and_deleted_ones_stay_gone() {
        let dir = std::env::temp_dir().join(format!("undavi-examples-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A folder from an older version: some examples, one of them edited, no record.
        std::fs::write(dir.join("kaleidoscope.wgsl"), "// mine now").unwrap();
        std::fs::write(dir.join("ripple.wgsl"), EXAMPLES[1].1).unwrap();
        let written = install_examples(&dir).unwrap();
        assert!(!written.contains(&"kaleidoscope.wgsl") && !written.contains(&"ripple.wgsl"));
        assert_eq!(written.len(), EXAMPLES.len() - 2);
        assert_eq!(
            std::fs::read_to_string(dir.join("kaleidoscope.wgsl")).unwrap(),
            "// mine now",
            "edits are kept"
        );

        // Delete one: it doesn't come back.
        std::fs::remove_file(dir.join("orbit.wgsl")).unwrap();
        assert!(install_examples(&dir).unwrap().is_empty());
        assert!(!dir.join("orbit.wgsl").exists());

        // The library brings them in on its first scan of an existing folder.
        let fresh = dir.join("fresh");
        std::fs::create_dir_all(&fresh).unwrap();
        let mut lib = Library {
            examples_due: true,
            ..Library::new(Some(fresh.clone()))
        };
        lib.rescan();
        assert_eq!(lib.entries.len(), BUILTINS.len() + EXAMPLES.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bands_follow_the_spectrum() {
        // 48 kHz, 4096-point FFT: loud lows, quiet highs.
        let mags: Vec<f32> = (0..=2048)
            .map(|k| if k < 20 { -10.0 } else { -90.0 })
            .collect();
        let b = bands(&mags, 48_000.0, 4096, -80.0, 0.0);
        assert!(b[0] > 0.8, "{b:?}");
        assert_eq!(b[BANDS - 1], 0.0);
        let mut audio = Audio::default();
        for _ in 0..60 {
            audio.follow(Some(&b), 0.5, 0.3, 1.0 / 60.0);
        }
        assert!(audio.bass > audio.treble);
        assert_eq!(audio.beat, 0.5);
        // Silence: everything falls back.
        for _ in 0..120 {
            audio.follow(None, 0.0, 0.0, 1.0 / 60.0);
        }
        assert!(audio.bass < 0.01);
    }
}
