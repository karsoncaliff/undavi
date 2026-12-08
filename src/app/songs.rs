//! Presets for songs: a preset (or a group) can be for songs, and is used while one of
//! them plays. When the next song starts, each section its presets changed goes back to
//! how it was, unless it was changed while the song played.

use super::settings::Editing;
use super::{App, Message};
use crate::settings::{PresetId, SectionId, Sections, Song};
use iced::Task;

/// The song playing, and what its presets changed.
#[derive(Debug)]
pub(crate) struct Playing {
    song: Song,
    /// What its presets changed, if it has any.
    switched: Option<Switched>,
}

/// What a song's presets changed.
#[derive(Debug)]
struct Switched {
    /// The settings before them.
    before: Sections,
    /// The settings as they left them, and as Undavi itself changed them since (the
    /// sensitivity auto-gain sets, say), to tell those changes from the user's.
    after: Sections,
    /// The sections they changed that the user hasn't since: those go back to `before`
    /// when the song ends.
    changed: Vec<SectionId>,
}

impl App {
    /// The song playing, the way presets are for one (not one without a title).
    pub(crate) fn playing_song(&self) -> Option<Song> {
        let t = self.track.as_ref()?;
        (!t.title.trim().is_empty()).then(|| Song::new(&t.title, &t.artist, &t.album))
    }

    /// When another song starts (or none plays): put back what the last one's presets
    /// changed, then use the new one's, its group first and then its presets. While the
    /// settings are open, a new song is only noted: they stay as they are.
    pub(crate) fn follow_song(&mut self) -> Task<Message> {
        let track = (self.track.as_ref()).filter(|t| !t.title.trim().is_empty());
        let same = match (&self.song_presets, track) {
            (Some(p), Some(t)) => p.song.is(&t.title, &t.artist, &t.album),
            (None, None) => true,
            _ => false,
        };
        if same {
            return Task::none();
        }
        let last = self.song_presets.take();
        let song = self.playing_song();
        if self.settings.open {
            self.song_presets = song.map(|song| Playing {
                song,
                switched: None,
            });
            return Task::none();
        }
        let mut tasks = Vec::new();
        if let Some(last) = last.and_then(|l| l.switched)
            && !last.changed.is_empty()
        {
            if last.changed.contains(&SectionId::Sound) {
                self.processor.cancel_calibration();
            }
            tasks.push(self.change_sections(|s, _| {
                for &id in &last.changed {
                    s.restore_section(&last.before, id);
                }
            }));
        }
        if let Some(song) = song {
            let (group, presets) = self.sections.for_song(&song);
            let switched = (group.is_some() || !presets.is_empty()).then(|| {
                let before = self.sections.clone();
                let in_group =
                    |id| group.is_some_and(|g| self.sections.groups[g].presets.contains_key(&id));
                if in_group(SectionId::Sound)
                    || presets.iter().any(|(id, _)| *id == SectionId::Sound)
                {
                    self.processor.cancel_calibration();
                }
                tasks.push(self.change_sections(|s, fill| {
                    if let Some(g) = group {
                        s.select_group(g, fill);
                    }
                    for (id, i) in presets {
                        s.get_mut(id).select(&PresetId::Yours(i), fill);
                    }
                }));
                let changed = (SectionId::ALL.into_iter())
                    .filter(|&id| self.sections.section_differs(&before, id))
                    .collect();
                Switched {
                    before,
                    after: self.sections.clone(),
                    changed,
                }
            });
            self.song_presets = Some(Playing { song, switched });
        }
        Task::batch(tasks)
    }

    /// After a message, see what changed in the sections a song's presets changed: the
    /// user's changes (`by_user`) stay when the song ends, and Undavi's own (each frame)
    /// count as how the presets left them.
    pub(crate) fn note_song_changes(&mut self, by_user: bool) {
        let Some(s) = (self.song_presets.as_mut()).and_then(|p| p.switched.as_mut()) else {
            return;
        };
        if s.changed.is_empty() || self.sections == s.after {
            return;
        }
        if by_user {
            let now = &self.sections;
            s.changed.retain(|&id| !now.section_differs(&s.after, id));
        }
        s.after = self.sections.clone();
    }

    /// The settings to save. A song's presets aren't saved as the ones in use (where
    /// nobody changed them since), so a start during another song doesn't begin with
    /// them.
    pub(crate) fn saved_sections(&self) -> Sections {
        let mut out = self.sections.clone();
        if let Some(s) = self.song_presets.as_ref().and_then(|p| p.switched.as_ref()) {
            for &id in &s.changed {
                out.restore_section(&s.before, id);
            }
        }
        out
    }

    /// The songs a preset (or group) is for.
    pub(crate) fn songs_of(&self, what: Editing) -> &[Song] {
        let songs = match what {
            Editing::Preset(id, i) => self.sections.get(id).presets().get(i).map(|p| &p.songs),
            Editing::Group(i) => self.sections.groups.get(i).map(|g| &g.songs),
        };
        songs.map_or(&[], Vec::as_slice)
    }

    /// The same, to change them.
    fn songs_mut(&mut self, what: Editing) -> Option<&mut Vec<Song>> {
        match what {
            Editing::Preset(id, i) => {
                (self.sections.get_mut(id).presets_mut().get_mut(i)).map(|p| &mut p.songs)
            }
            Editing::Group(i) => self.sections.groups.get_mut(i).map(|g| &mut g.songs),
        }
    }

    /// Have a preset (or group) be for the song playing too.
    pub(crate) fn add_song(&mut self, what: Editing) {
        let Some(song) = self.playing_song() else {
            return;
        };
        if let Some(songs) = self.songs_mut(what)
            && !songs.iter().any(|s| s.is_song(&song))
        {
            songs.push(song);
            self.mark_dirty();
        }
    }

    /// Have a preset (or group) no longer be for its `k`th song.
    pub(crate) fn remove_song(&mut self, what: Editing, k: usize) {
        if let Some(songs) = self.songs_mut(what)
            && k < songs.len()
        {
            songs.remove(k);
            self.mark_dirty();
        }
    }
}
