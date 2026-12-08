//! Playing a song from a file: mp3, FLAC, WAV or Ogg Vorbis.
//!
//! The file is decoded on a thread of its own (symphonia) into a buffer that the
//! default output plays from (cpal). What's played goes to the [`Capture`](super::Capture)
//! too, at its volume, the way a recording would, so the bars show exactly what's
//! heard. The song's tags and cover make the [`Track`] the app shows, and the playback
//! bar's [`Command`]s work the [`Player`] through its [`Handle`].

use crate::media::{Artwork, Command, Track};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTag, StandardVisualKey};
use symphonia::core::units::{Time, TimeBase};

/// What the files it plays end with.
pub const EXTENSIONS: [&str; 4] = ["mp3", "flac", "wav", "ogg"];

/// How much decoded sound waits to be played: about half a second.
const AHEAD_FRAMES: usize = 1 << 15;

/// No seek asked for.
const NO_SEEK: u64 = u64::MAX;

/// A song's details, from its tags.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    /// What its tags call it.
    pub title: Option<String>,
    /// Who it's by.
    pub artist: Option<String>,
    /// The album it's on.
    pub album: Option<String>,
    /// The cover (the front cover, if it says which), as an image file.
    pub cover: Option<Arc<[u8]>>,
}

/// What the player's threads and the app share.
struct State {
    /// Whether it's playing (not paused, and not at the end).
    playing: AtomicBool,
    /// The decoder has decoded the last of the file.
    ended: AtomicBool,
    /// Everything was played: it stopped at the end.
    finished: AtomicBool,
    /// Start again at the end.
    repeat: AtomicBool,
    /// The volume, 0.0..=1.0, as `f32` bits.
    volume: AtomicU32,
    /// Where to go (in milliseconds), or [`NO_SEEK`].
    seek: AtomicU64,
    /// Where the song was (in milliseconds) when the output started counting
    /// `played` from 0.
    base: AtomicU64,
    /// Frames played since then, at the output's rate.
    played: AtomicU64,
    /// Set by the decoder after a seek: the output drops what it has, starts counting
    /// again from `base`, and clears it.
    flush: AtomicBool,
    /// The player is gone: the decoder stops.
    stop: AtomicBool,
}

impl State {
    /// Playing, from the start.
    fn new() -> Self {
        Self {
            playing: AtomicBool::new(true),
            ended: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            repeat: AtomicBool::new(false),
            volume: AtomicU32::new(1.0f32.to_bits()),
            seek: AtomicU64::new(NO_SEEK),
            base: AtomicU64::new(0),
            played: AtomicU64::new(0),
            flush: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        }
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
}

/// What the app keeps of a song.
struct Song {
    tags: Tags,
    /// What it shows without a title: the file's name.
    name: String,
    /// The file, as a `file://` URL (for `.lrc` files next to it).
    url: String,
    length: Option<Duration>,
}

impl Song {
    fn new(path: &Path, opened: &Opened) -> Self {
        Self {
            tags: opened.tags.clone(),
            name: path
                .file_stem()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            url: file_url(path),
            length: opened.length,
        }
    }
}

/// The way to a [`Player`] from the app: its [`Track`], and commands.
#[derive(Clone)]
pub struct Handle {
    state: Arc<State>,
    song: Arc<Song>,
    /// The output's frames per second.
    rate: u32,
}

impl Handle {
    /// Where the song is now: where it's going, while it seeks, and its end once it's
    /// played.
    fn position(&self) -> Duration {
        let s = &self.state;
        if s.finished.load(Ordering::Relaxed)
            && let Some(len) = self.song.length
        {
            return len;
        }
        let seek = s.seek.load(Ordering::Relaxed);
        let base = s.base.load(Ordering::Relaxed);
        let ms = if seek != NO_SEEK {
            seek
        } else if s.flush.load(Ordering::Relaxed) {
            base
        } else {
            base + s.played.load(Ordering::Relaxed) * 1000 / u64::from(self.rate.max(1))
        };
        let at = Duration::from_millis(ms);
        self.song.length.map_or(at, |len| at.min(len))
    }

    /// The song as the app shows it, at `now`.
    pub fn track(&self, now: Instant) -> Track {
        let s = &self.state;
        let tags = &self.song.tags;
        Track {
            title: tags.title.clone().unwrap_or_else(|| self.song.name.clone()),
            artist: tags.artist.clone().unwrap_or_default(),
            album: tags.album.clone().unwrap_or_default(),
            art: tags.cover.clone().map(Artwork::File),
            url: Some(self.song.url.clone()),
            length: self.song.length,
            position: self.position(),
            sampled_at: now,
            playing: s.playing.load(Ordering::Relaxed),
            repeat: s.repeat.load(Ordering::Relaxed),
            volume: Some(f64::from(s.volume())),
            can_seek: true,
            player_bus: "undavi".into(),
            player_name: "Undavi".into(),
        }
    }

    fn seek(&self, to: Duration) {
        let to = self.song.length.map_or(to, |len| to.min(len));
        let ms = u64::try_from(to.as_millis()).unwrap_or(NO_SEEK - 1);
        self.state.seek.store(ms, Ordering::Relaxed);
    }

    /// Do what the playback bar asks. (There's one song: Next does nothing, and
    /// Previous goes back to its start.)
    pub fn command(&self, command: &Command) {
        let s = &self.state;
        match command {
            Command::PlayPause => {
                if s.finished.swap(false, Ordering::Relaxed) {
                    self.seek(Duration::ZERO);
                    s.playing.store(true, Ordering::Relaxed);
                } else {
                    s.playing.fetch_xor(true, Ordering::Relaxed);
                }
            }
            Command::Next => {}
            Command::Previous => {
                s.finished.store(false, Ordering::Relaxed);
                self.seek(Duration::ZERO);
            }
            Command::SeekTo(to) => {
                s.finished.store(false, Ordering::Relaxed);
                self.seek(*to);
            }
            Command::SetRepeat(on) => s.repeat.store(*on, Ordering::Relaxed),
            Command::SetVolume(v) => {
                let v = (*v as f32).clamp(0.0, 1.0);
                s.volume.store(v.to_bits(), Ordering::Relaxed);
            }
        }
    }
}

/// A song playing (or paused) on the default output. Dropping it stops it.
pub struct Player {
    handle: Handle,
    /// (Kept alive: dropping it stops the output.)
    _stream: cpal::Stream,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.handle.state.stop.store(true, Ordering::Relaxed);
    }
}

/// A file opened for decoding.
struct Opened {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    rate: u32,
    time_base: Option<TimeBase>,
    tags: Tags,
    length: Option<Duration>,
}

/// Open `path` and find its sound.
fn open(path: &Path) -> Result<Opened, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("it isn't a song Undavi can play ({e})"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("there's no sound in it")?;
    let params = (track.codec_params.as_ref())
        .and_then(|p| p.audio())
        .ok_or("there's no sound in it")?;
    let rate = params.sample_rate.ok_or("it doesn't say its sample rate")?;
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| format!("it's in a format Undavi can't play ({e})"))?;
    let (id, time_base) = (track.id, track.time_base);
    let length = match (time_base, track.duration) {
        (Some(tb), Some(dur)) => tb.calc_duration(dur),
        _ => None,
    }
    .map(|t| Duration::from_secs_f64(t.as_secs_f64().max(0.0)))
    .or_else(|| {
        let frames = track.num_frames?;
        Some(Duration::from_secs_f64(frames as f64 / f64::from(rate)))
    });
    let tags = tags_of(format.as_mut(), id);
    Ok(Opened {
        format,
        decoder,
        track: id,
        rate,
        time_base,
        tags,
        length,
    })
}

/// The song's details, from every set of tags it has (an mp3's ID3 tags, and the
/// container's own): the first title, artist and album, and the front cover (or else
/// the first picture).
fn tags_of(format: &mut dyn FormatReader, track: u32) -> Tags {
    let mut tags = Tags::default();
    let mut front = false;
    let mut log = format.metadata();
    loop {
        if let Some(revision) = log.current() {
            let theirs = (revision.per_track.iter())
                .filter(|t| t.track_id == u64::from(track))
                .map(|t| &t.metadata);
            for container in std::iter::once(&revision.media).chain(theirs) {
                for tag in &container.tags {
                    let (field, value) = match &tag.std {
                        Some(StandardTag::TrackTitle(v)) => (&mut tags.title, v),
                        Some(StandardTag::Artist(v)) => (&mut tags.artist, v),
                        Some(StandardTag::Album(v)) => (&mut tags.album, v),
                        _ => continue,
                    };
                    // (RIFF INFO strings end with NULs.)
                    let value = value.trim_matches(|c: char| c.is_whitespace() || c == '\0');
                    if field.is_none() && !value.is_empty() {
                        *field = Some(value.to_string());
                    }
                }
                for visual in &container.visuals {
                    let is_front = visual.usage == Some(StandardVisualKey::FrontCover);
                    if tags.cover.is_none() || (is_front && !front) {
                        tags.cover = Some(Arc::from(&*visual.data));
                        front = is_front;
                    }
                }
            }
        }
        if log.pop().is_none() {
            break;
        }
    }
    tags
}

/// A file's `file://` URL (what players give for local songs).
fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let mut url = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for b in path.bytes() {
        match b {
            b'%' | b' ' | b'#' | b'?' | 0x80.. => url.push_str(&format!("%{b:02X}")),
            _ => url.push(char::from(b)),
        }
    }
    url
}

/// Linear interpolation from one rate to another, for an output that won't take the
/// file's rate (the system resamples where it can).
struct Resample {
    /// Input frames per output frame.
    step: f64,
    /// Where the next output frame is, in input frames after `last` (the last frame of
    /// what came before).
    at: f64,
    last: (f32, f32),
}

impl Resample {
    fn new(from: u32, to: u32) -> Self {
        Self {
            step: f64::from(from) / f64::from(to),
            at: 1.0,
            last: (0.0, 0.0),
        }
    }

    /// Resample left/right pairs onto the end of `out`.
    fn run(&mut self, pairs: &[f32], out: &mut Vec<f32>) {
        let n = pairs.len() / 2;
        if n == 0 {
            return;
        }
        let frame = |k: usize| match k {
            0 => self.last,
            k => (pairs[2 * k - 2], pairs[2 * k - 1]),
        };
        while self.at < n as f64 {
            let i = self.at as usize;
            let t = (self.at - i as f64) as f32;
            let (a, b) = (frame(i), frame(i + 1));
            out.push(a.0 + (b.0 - a.0) * t);
            out.push(a.1 + (b.1 - a.1) * t);
            self.at += self.step;
        }
        self.at -= n as f64;
        self.last = frame(n);
    }
}

/// Decode the file into the output's buffer until the player is gone: seeking when
/// asked, and waiting at the end for a seek (or repeat).
fn decode(mut song: Opened, state: &State, mut ahead: HeapProd<f32>, out_rate: u32) {
    let mut resample = (song.rate != out_rate).then(|| Resample::new(song.rate, out_rate));
    let mut decoded: Vec<f32> = Vec::new();
    let mut pairs: Vec<f32> = Vec::new();
    let mut ready: Vec<f32> = Vec::new();
    // Frames to drop after a seek, to land exactly where it was asked.
    let mut skip: u64 = 0;
    loop {
        if state.stop.load(Ordering::Relaxed) {
            return;
        }
        let seek = state.seek.load(Ordering::Relaxed);
        if seek != NO_SEEK {
            skip = seek_to(&mut song, state, seek);
            if let Some(r) = &mut resample {
                *r = Resample::new(song.rate, out_rate);
            }
            ready.clear();
            continue;
        }
        // What's decoded goes out as there's room for it.
        if !ready.is_empty() {
            let room = ahead.vacant_len() & !1;
            let n = ready.len().min(room);
            ahead.push_slice(&ready[..n]);
            ready.drain(..n);
            if !ready.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
            continue;
        }
        if state.ended.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let packet = match song.format.next_packet() {
            Ok(Some(packet)) => packet,
            // The end (a chained Ogg stream ends here too).
            Ok(None) | Err(Error::ResetRequired) => {
                state.ended.store(true, Ordering::Relaxed);
                continue;
            }
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                state.ended.store(true, Ordering::Relaxed);
                continue;
            }
            Err(e) => {
                eprintln!("undavi: couldn't read on in the song: {e}");
                state.ended.store(true, Ordering::Relaxed);
                continue;
            }
        };
        if packet.track_id != song.track {
            continue;
        }
        let audio = match song.decoder.decode(&packet) {
            Ok(audio) => audio,
            // A damaged bit of the file: skipped.
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(e) => {
                eprintln!("undavi: couldn't decode the song: {e}");
                state.ended.store(true, Ordering::Relaxed);
                continue;
            }
        };
        let channels = audio.spec().channels().count().max(1);
        decoded.resize(audio.samples_interleaved(), 0.0);
        audio.copy_to_slice_interleaved(&mut decoded[..]);
        pairs.clear();
        for frame in decoded.chunks(channels) {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let (l, r) = super::stereo_pair(frame.iter().copied());
            pairs.push(l);
            pairs.push(r);
        }
        match &mut resample {
            Some(r) => r.run(&pairs, &mut ready),
            None => ready.extend_from_slice(&pairs),
        }
    }
}

/// Move `song` to `millis` in (the seek `state` asks for), and have the output drop
/// what it has queued and count from there. Returns how many frames to drop to land
/// exactly there (a seek lands at or before where it was asked).
fn seek_to(song: &mut Opened, state: &State, millis: u64) -> u64 {
    let target = Time::from_millis(i64::try_from(millis).unwrap_or(i64::MAX));
    let to = SeekTo::Time {
        time: target,
        track_id: Some(song.track),
    };
    let landed = match song.format.seek(SeekMode::Accurate, to) {
        Ok(seeked) => (song.time_base)
            .and_then(|tb| tb.calc_time(seeked.actual_ts))
            .map_or(target.as_secs_f64(), |t| t.as_secs_f64()),
        Err(e) => {
            eprintln!("undavi: couldn't seek: {e}");
            target.as_secs_f64()
        }
    };
    song.decoder.reset();
    // What's queued goes (the output says when), and the output counts from here.
    state.base.store(millis, Ordering::Relaxed);
    state.flush.store(true, Ordering::Relaxed);
    let asked = Instant::now();
    while state.flush.load(Ordering::Relaxed)
        && !state.stop.load(Ordering::Relaxed)
        && asked.elapsed() < Duration::from_secs(1)
    {
        std::thread::sleep(Duration::from_millis(2));
    }
    state.flush.store(false, Ordering::Relaxed);
    // (Unless another seek was asked for meanwhile.)
    let _ = (state.seek).compare_exchange(millis, NO_SEEK, Ordering::Relaxed, Ordering::Relaxed);
    state.ended.store(false, Ordering::Relaxed);
    ((target.as_secs_f64() - landed).max(0.0) * f64::from(song.rate)) as u64
}

/// A song that started playing: the player, what it plays for the capture (left/right
/// pairs), and at what rate.
pub struct Started {
    /// The song playing.
    pub player: Player,
    /// What it plays, for the capture: left/right pairs.
    pub capture: HeapCons<f32>,
    /// Their rate, in frames per second.
    pub rate: u32,
}

impl Player {
    /// Open the song at `path` and start playing it on `host`'s default output (`dead` is
    /// set if the output goes away for good).
    ///
    /// # Errors
    ///
    /// A readable message when the file can't be read or played, or the output can't be
    /// opened.
    pub fn start(host: &cpal::Host, path: &Path, dead: Arc<AtomicBool>) -> Result<Started, String> {
        let song = open(path)?;
        let device = host
            .default_output_device()
            .ok_or("there's no sound output")?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("no usable output config: {e}"))?;
        let channels = usize::from(supported.channels().max(1));
        let state = Arc::new(State::new());

        // The file's own rate where the output takes it (the system resamples), or else
        // the output's (and it's resampled here).
        let mut rates = vec![song.rate, supported.sample_rate()];
        rates.dedup();
        let built = rates.into_iter().find_map(|rate| {
            let config = cpal::StreamConfig {
                channels: channels as u16,
                sample_rate: rate,
                buffer_size: cpal::BufferSize::Default,
            };
            let (ahead, queued) = HeapRb::<f32>::new(2 * AHEAD_FRAMES).split();
            let size = (rate as usize)
                .next_power_of_two()
                .max(2 * super::MAX_FFT_SIZE);
            let (played, capture) = HeapRb::<f32>::new(2 * size).split();
            let out = Output {
                state: state.clone(),
                ahead: queued,
                pairs: vec![0.0; 2 * AHEAD_FRAMES],
                channels,
                capture: played,
            };
            match output(
                &device,
                &config,
                supported.sample_format(),
                out,
                dead.clone(),
            ) {
                Ok(stream) => Some((stream, ahead, capture, rate)),
                Err(e) => {
                    eprintln!("undavi: the sound output won't take {rate} Hz: {e}");
                    None
                }
            }
        });
        let (stream, ahead, capture, rate) = built.ok_or("couldn't open the sound output")?;
        let handle = Handle {
            state: state.clone(),
            song: Arc::new(Song::new(path, &song)),
            rate,
        };
        // (The output first: if it won't start, there's no decoder left behind. It plays
        // silence until the decoder has something.)
        stream
            .play()
            .map_err(|e| format!("couldn't start the sound output: {e}"))?;
        let decoding = state.clone();
        std::thread::Builder::new()
            .name("undavi-file".into())
            .spawn(move || decode(song, &decoding, ahead, rate))
            .map_err(|e| format!("couldn't start decoding: {e}"))?;
        let player = Self {
            handle,
            _stream: stream,
        };
        Ok(Started {
            player,
            capture,
            rate,
        })
    }

    /// The way to it from the app.
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

/// What the output's callback has.
struct Output {
    state: Arc<State>,
    ahead: HeapCons<f32>,
    /// Room for what's taken from `ahead` (left/right pairs).
    pairs: Vec<f32>,
    channels: usize,
    /// Where what's played goes, for the bars.
    capture: HeapProd<f32>,
}

impl Output {
    /// Fill `frames` frames of output (through `put(index, sample)`), and send what's
    /// played to the capture.
    fn fill(&mut self, frames: usize, mut put: impl FnMut(usize, f32)) {
        let s = &self.state;
        if s.flush.load(Ordering::Relaxed) {
            self.ahead.clear();
            s.played.store(0, Ordering::Relaxed);
            s.flush.store(false, Ordering::Relaxed);
        }
        let want = (2 * frames).min(self.pairs.len());
        // (Not what's queued from before a seek: silence until the decoder is there.)
        let seeking = s.seek.load(Ordering::Relaxed) != NO_SEEK;
        let playing = s.playing.load(Ordering::Relaxed);
        let got = if playing && !seeking {
            self.ahead.pop_slice(&mut self.pairs[..want]) & !1
        } else {
            0
        };
        let volume = s.volume();
        let channels = self.channels;
        for frame in 0..frames {
            let (l, r) = if 2 * frame < got {
                (self.pairs[2 * frame], self.pairs[2 * frame + 1])
            } else {
                (0.0, 0.0)
            };
            for c in 0..channels {
                let v = match (channels, c) {
                    (1, _) => (l + r) / 2.0,
                    (_, 0) => l,
                    (_, 1) => r,
                    _ => 0.0,
                };
                put(frame * channels + c, v * volume);
            }
        }
        s.played.fetch_add((got / 2) as u64, Ordering::Relaxed);
        // The bars show what's heard: the song at its volume.
        for v in &mut self.pairs[..got] {
            *v *= volume;
        }
        let room = self.capture.vacant_len() & !1;
        self.capture.push_slice(&self.pairs[..got.min(room)]);
        // At the end: again, or stop there.
        if got == 0 && playing && !seeking && s.ended.load(Ordering::Relaxed) {
            if s.repeat.load(Ordering::Relaxed) {
                let _ = s
                    .seek
                    .compare_exchange(NO_SEEK, 0, Ordering::Relaxed, Ordering::Relaxed);
            } else {
                s.playing.store(false, Ordering::Relaxed);
                s.finished.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// The output stream, in the device's sample format.
fn output(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    mut out: Output,
    dead: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error> {
    let on_error = move |e: cpal::Error| {
        if super::is_fatal(e.kind()) {
            if !dead.swap(true, Ordering::Relaxed) {
                eprintln!("undavi: sound output lost: {e}");
            }
        } else if e.kind() != cpal::ErrorKind::Xrun {
            eprintln!("undavi: sound output error: {e}");
        }
    };
    macro_rules! build {
        ($t:ty, $from_f32:expr) => {
            device.build_output_stream::<$t, _, _>(
                config.clone(),
                move |data: &mut [$t], _| {
                    let frames = data.len() / out.channels;
                    out.fill(frames, |i, v| data[i] = $from_f32(v));
                },
                on_error,
                None,
            )
        };
    }
    match format {
        cpal::SampleFormat::I16 => build!(i16, |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16),
        cpal::SampleFormat::I32 => {
            build!(
                i32,
                |v: f32| (f64::from(v.clamp(-1.0, 1.0)) * 2_147_483_647.0) as i32
            )
        }
        _ => build!(f32, |v: f32| v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn urls_are_what_players_give() {
        let url = file_url(Path::new("/music/a b/100%.mp3"));
        assert_eq!(url, "file:///music/a%20b/100%25.mp3");
        assert_eq!(
            crate::art::file_path(&url).unwrap(),
            PathBuf::from("/music/a b/100%.mp3")
        );
    }

    #[test]
    fn resampling_keeps_the_sound_and_its_length() {
        // One second of a ramp at 44.1 kHz, to 48 kHz, in pieces.
        let pairs: Vec<f32> = (0..44_100).flat_map(|i| [i as f32, -(i as f32)]).collect();
        let mut r = Resample::new(44_100, 48_000);
        let mut out = Vec::new();
        for piece in pairs.chunks(2 * 1000) {
            r.run(piece, &mut out);
        }
        let frames = out.len() / 2;
        assert!((47_990..=48_000).contains(&frames), "{frames}");
        // Still a ramp, at the new rate.
        for k in (0..frames).step_by(997) {
            let want = k as f32 * 44_100.0 / 48_000.0;
            assert!(
                (out[2 * k] - want).abs() < 0.01,
                "{k}: {} {want}",
                out[2 * k]
            );
            assert_eq!(out[2 * k + 1], -out[2 * k]);
        }
    }

    /// A WAV file: `seconds` of a 440 Hz tone at `rate`, in stereo, with these tags
    /// (RIFF INFO: title, artist, album).
    fn wav(rate: u32, seconds: f32, tags: [&str; 3]) -> Vec<u8> {
        let frames = (rate as f32 * seconds) as usize;
        let mut data = Vec::new();
        for i in 0..frames {
            let v = (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin() * 0.5;
            let v = ((v * 32767.0) as i16).to_le_bytes();
            data.extend(v);
            data.extend(v);
        }
        let mut info = b"INFO".to_vec();
        for (id, text) in [b"INAM", b"IART", b"IPRD"].iter().zip(tags) {
            let mut text = text.as_bytes().to_vec();
            text.push(0);
            if text.len() % 2 == 1 {
                text.push(0);
            }
            info.extend(*id);
            info.extend((text.len() as u32).to_le_bytes());
            info.extend(text);
        }
        let mut fmt = Vec::new();
        fmt.extend(1u16.to_le_bytes()); // PCM
        fmt.extend(2u16.to_le_bytes());
        fmt.extend(rate.to_le_bytes());
        fmt.extend((rate * 4).to_le_bytes());
        fmt.extend(4u16.to_le_bytes());
        fmt.extend(16u16.to_le_bytes());
        let mut body = b"WAVE".to_vec();
        for (id, chunk) in [(b"fmt ", fmt), (b"LIST", info), (b"data", data)] {
            body.extend(id);
            body.extend((chunk.len() as u32).to_le_bytes());
            body.extend(chunk);
        }
        let mut file = b"RIFF".to_vec();
        file.extend((body.len() as u32).to_le_bytes());
        file.extend(body);
        file
    }

    /// An mp3 file: an ID3v2.3 tag (title, artist, album, and `cover` as the front cover),
    /// then `frames` MPEG-1 Layer III frames of silence (128 kbit/s, 44.1 kHz).
    fn mp3(frames: usize, cover: &[u8]) -> Vec<u8> {
        let frame = |id: &[u8], body: Vec<u8>| {
            let mut f = id.to_vec();
            f.extend((body.len() as u32).to_be_bytes());
            f.extend([0, 0]);
            f.extend(body);
            f
        };
        let text = |s: &str| [&[0u8][..], s.as_bytes()].concat();
        let mut picture = b"\0image/png\0\x03\0".to_vec();
        picture.extend(cover);
        let mut tag = Vec::new();
        tag.extend(frame(b"TIT2", text("Quiet")));
        tag.extend(frame(b"TPE1", text("Nobody")));
        tag.extend(frame(b"TALB", text("Tests")));
        tag.extend(frame(b"APIC", picture));
        let size = tag.len() as u32;
        let syncsafe = [size >> 21, size >> 14, size >> 7, size].map(|b| (b & 0x7f) as u8);
        let mut file = b"ID3\x03\0\0".to_vec();
        file.extend(syncsafe);
        file.extend(tag);
        for _ in 0..frames {
            // (All zeros after the header: nothing to play.)
            let mut frame = vec![0u8; 417];
            frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
            file.extend(frame);
        }
        file
    }

    /// A file of a test's own, in a folder of its own (never the user's).
    fn scratch(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("undavi-file-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// A player without a sound device: the test plays the part of the output.
    struct Rig {
        handle: Handle,
        out: Output,
        capture: HeapCons<f32>,
        decoding: Option<std::thread::JoinHandle<()>>,
    }

    impl Rig {
        fn new(path: &Path, rate: u32) -> Self {
            let song = open(path).unwrap();
            let state = Arc::new(State::new());
            let (ahead, queued) = HeapRb::<f32>::new(2 * AHEAD_FRAMES).split();
            let (played, capture) = HeapRb::<f32>::new(1 << 20).split();
            let handle = Handle {
                state: state.clone(),
                song: Arc::new(Song::new(path, &song)),
                rate,
            };
            let out = Output {
                state: state.clone(),
                ahead: queued,
                pairs: vec![0.0; 2 * AHEAD_FRAMES],
                channels: 2,
                capture: played,
            };
            let decoding = Some(std::thread::spawn(move || {
                decode(song, &state, ahead, rate)
            }));
            Self {
                handle,
                out,
                capture,
                decoding,
            }
        }

        /// Play the way the output would, 1024 frames at a time, until `done` (or a few
        /// seconds pass). Returns what was played, as frames of two channels.
        fn play_until(&mut self, done: impl Fn(&Self) -> bool) -> Vec<f32> {
            let mut heard = Vec::new();
            let start = Instant::now();
            while !done(self) && start.elapsed() < Duration::from_secs(10) {
                let mut buf = vec![0.0; 2 * 1024];
                self.out.fill(1024, |i, v| buf[i] = v);
                heard.extend(buf);
                std::thread::sleep(Duration::from_millis(1));
            }
            heard
        }

        fn finished(&self) -> bool {
            self.handle.state.finished.load(Ordering::Relaxed)
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.handle.state.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.decoding.take() {
                t.join().unwrap();
            }
        }
    }

    #[test]
    fn a_wav_says_what_it_is() {
        let path = scratch("tone.wav", &wav(44_100, 1.0, ["Tone", "Tester", "Waves"]));
        let song = open(&path).unwrap();
        assert_eq!(song.rate, 44_100);
        assert_eq!(song.length, Some(Duration::from_secs(1)));
        // (With the patch in vendor/symphonia-format-riff: it reads them, then dropped
        // them.)
        assert_eq!(song.tags.title.as_deref(), Some("Tone"));
        assert_eq!(song.tags.artist.as_deref(), Some("Tester"));
        assert_eq!(song.tags.album.as_deref(), Some("Waves"));
        // Without tags, the file's name stands in for the title.
        let bare = scratch("bare.wav", &wav(44_100, 0.1, ["", "", ""]));
        let rig = Rig::new(&bare, 44_100);
        assert_eq!(rig.handle.track(Instant::now()).title, "bare");
        drop(rig);
        let _ = std::fs::remove_dir_all(bare.parent().unwrap());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_mp3_says_what_it_is_and_shows_its_cover() {
        let cover = b"\x89PNG\r\n\x1a\nnot really";
        let path = scratch("quiet.mp3", &mp3(40, cover));
        let song = open(&path).unwrap();
        assert_eq!(song.rate, 44_100);
        assert_eq!(song.tags.title.as_deref(), Some("Quiet"));
        assert_eq!(song.tags.artist.as_deref(), Some("Nobody"));
        assert_eq!(song.tags.album.as_deref(), Some("Tests"));
        assert_eq!(song.tags.cover.as_deref(), Some(&cover[..]));
        // 40 frames of 1152 samples: about a second.
        let len = song.length.unwrap().as_secs_f64();
        assert!((0.9..1.1).contains(&len), "{len}");
        // It plays (silence) to the end.
        let mut rig = Rig::new(&path, 44_100);
        let heard = rig.play_until(Rig::finished);
        assert!(rig.finished());
        assert!(heard.iter().all(|&v| v == 0.0));
        let track = rig.handle.track(Instant::now());
        assert_eq!((track.title.as_str(), track.playing), ("Quiet", false));
        assert!(matches!(track.art, Some(Artwork::File(_))));
        drop(rig);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn what_isnt_a_song_says_so() {
        let path = scratch("notes.mp3", b"just some notes, not a song at all");
        let e = open(&path).err().unwrap();
        assert!(e.contains("isn't a song"), "{e}");
        assert!(open(Path::new("/nowhere/at/all.mp3")).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_song_plays_to_its_end_and_the_bars_get_it_too() {
        let path = scratch("play.wav", &wav(44_100, 1.0, ["Tone", "", ""]));
        let mut rig = Rig::new(&path, 44_100);
        let heard = rig.play_until(Rig::finished);
        let sound: Vec<&[f32]> = heard.chunks(2).filter(|f| f[0] != 0.0).collect();
        // All of it, and only it (give or take where 0 falls in the tone).
        assert!((44_000..=44_100).contains(&sound.len()), "{}", sound.len());
        assert_eq!(rig.capture.occupied_len(), 2 * 44_100);
        let track = rig.handle.track(Instant::now());
        assert_eq!(track.position, Duration::from_secs(1));
        assert!(!track.playing);
        // Play again: from the start.
        rig.handle.command(&Command::PlayPause);
        assert!(rig.handle.track(Instant::now()).playing);
        rig.play_until(|r| r.handle.state.played.load(Ordering::Relaxed) > 4096);
        let at = rig.handle.position();
        assert!(at < Duration::from_millis(500), "{at:?}");
        drop(rig);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn seeking_pausing_and_repeating() {
        let path = scratch("seek.wav", &wav(44_100, 2.0, ["Tone", "", ""]));
        let mut rig = Rig::new(&path, 44_100);
        rig.play_until(|r| r.handle.state.played.load(Ordering::Relaxed) > 2048);
        // To 1.5 s: it shows there at once, and plays the last half second.
        rig.handle
            .command(&Command::SeekTo(Duration::from_millis(1500)));
        assert_eq!(rig.handle.position(), Duration::from_millis(1500));
        let mut capture_before = rig.capture.occupied_len();
        let heard = rig.play_until(Rig::finished);
        let sound = heard.chunks(2).filter(|f| f[0] != 0.0).count();
        assert!((21_800..=22_400).contains(&sound), "{sound}");
        capture_before = rig.capture.occupied_len() - capture_before;
        assert!(capture_before < 2 * 23_000, "{capture_before}");
        // Paused: silence, and the bars get nothing.
        rig.handle.command(&Command::SeekTo(Duration::ZERO));
        rig.handle.command(&Command::PlayPause);
        rig.handle.command(&Command::PlayPause);
        let paused = rig.handle.track(Instant::now());
        assert!(!paused.playing);
        let before = rig.capture.occupied_len();
        let heard = rig.play_until({
            let start = Instant::now();
            move |_| start.elapsed() > Duration::from_millis(50)
        });
        assert!(heard.iter().all(|&v| v == 0.0));
        assert_eq!(rig.capture.occupied_len(), before);
        // Repeat: round it goes, past the end.
        rig.handle.command(&Command::SetRepeat(true));
        rig.handle
            .command(&Command::SeekTo(Duration::from_millis(1900)));
        rig.handle.command(&Command::PlayPause);
        rig.play_until(|r| r.handle.state.played.load(Ordering::Relaxed) > 44_100 / 2);
        assert!(!rig.finished());
        let at = rig.handle.position();
        assert!(at < Duration::from_millis(900), "{at:?}");
        // The bars get what's heard: at half the volume, half as loud; at none, nothing.
        let loudest = |s: &[f32]| s.iter().fold(0f32, |m, v| m.max(v.abs()));
        let at = |rig: &mut Rig, volume: f64| -> (f32, f32) {
            rig.handle.command(&Command::SetVolume(volume));
            rig.capture.clear();
            let heard = rig.play_until({
                let start = Instant::now();
                move |_| start.elapsed() > Duration::from_millis(30)
            });
            let mut bars = vec![0.0; rig.capture.occupied_len()];
            let n = rig.capture.pop_slice(&mut bars);
            (loudest(&heard), loudest(&bars[..n]))
        };
        let (heard, bars) = at(&mut rig, 1.0);
        assert!(heard > 0.4 && (bars - heard).abs() < 0.01, "{heard} {bars}");
        let (half, bars) = at(&mut rig, 0.5);
        assert!((half - heard / 2.0).abs() < 0.01, "{half}");
        assert!((bars - half).abs() < 0.01, "{bars}");
        assert_eq!(at(&mut rig, 0.0), (0.0, 0.0));
        drop(rig);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_playback_bar_works_the_song_through_media() {
        let path = scratch("media.wav", &wav(44_100, 1.0, ["Tone", "", ""]));
        let rig = Rig::new(&path, 44_100);
        let mut media = crate::media::Media::start();
        media.set_file(Some(rig.handle.clone()));
        let track = media.get_track().unwrap();
        assert_eq!((track.title.as_str(), track.playing), ("Tone", true));
        assert_eq!(track.length, Some(Duration::from_secs(1)));
        assert!(track.url.unwrap().ends_with("/media.wav"));
        media.send(Command::PlayPause);
        assert!(!media.get_track().unwrap().playing);
        media.send(Command::SeekTo(Duration::from_millis(250)));
        assert_eq!(
            media.get_track().unwrap().position,
            Duration::from_millis(250)
        );
        // The volume is kept for the next song.
        media.send(Command::SetVolume(0.3));
        media.set_file(None);
        assert!(
            media.get_track().is_none(),
            "the players again (none in tests)"
        );
        let next = Rig::new(&path, 44_100);
        assert_eq!(next.handle.track(Instant::now()).volume, Some(1.0));
        media.set_file(Some(next.handle.clone()));
        let volume = media.get_track().unwrap().volume.unwrap();
        assert!((volume - 0.3).abs() < 1e-6, "{volume}");
        drop(next);
        drop(rig);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_song_at_another_rate_is_resampled() {
        let path = scratch("rate.wav", &wav(22_050, 1.0, ["Tone", "", ""]));
        let mut rig = Rig::new(&path, 44_100);
        let heard = rig.play_until(Rig::finished);
        let sound = heard.chunks(2).filter(|f| f[0] != 0.0).count();
        assert!((43_900..=44_100).contains(&sound), "{sound}");
        assert_eq!(rig.handle.position(), Duration::from_secs(1));
        drop(rig);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
