//! Runs the capture backend on its own thread so blocking work (finishing a
//! file, writing a saved clip) never freezes the egui UI.
//!
//! The UI sends `Cmd`s and drains `Evt`s each frame; it never calls the recorder
//! directly.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use capture::{EncodeSettings, Mode};

use crate::games::Details;

pub(crate) enum Cmd {
    Start(Mode, Box<EncodeSettings>),
    /// Save the replay buffer as a clip in this folder, its name ending in what
    /// happened in the game, if known: the last so many seconds of it (a
    /// Save clip shortcut with a length), or all of it (`None`).
    SaveClip(PathBuf, Details, Option<u32>),
    /// Take a screenshot of what's recorded (with a capture of its own if
    /// nothing runs), into this folder.
    Screenshot(PathBuf, capture::VideoSource, crate::screenshot::Options),
    /// Change what the running capture records, if it can without a restart.
    UpdateVideo(capture::VideoSource),
    /// How far back the running replay buffer reaches.
    ReplaySeconds(u32),
    /// Switch a microphone source (by id) to another device.
    SetMic(String, String),
    /// Capture these audio sources from now on: added and taken out while
    /// capturing, where that can be (`capture::SOURCES_WHILE_CAPTURING`).
    SetSources(Vec<capture::sources::AudioSource>),
    /// Frame blending changed while capturing: looks a frame, and how
    /// they're weighed.
    SetBlend(u32, capture::BlendShape),
    /// Stop clipping, recording or streaming; a recording goes into this
    /// folder, named after what happened.
    Stop(Mode, Option<PathBuf>, Details),
    /// Stop everything, then signal once the file is finished (app being
    /// killed).
    StopAndAck(Sender<()>),
    /// The app is closing: end the thread (dropping the recorder finishes any
    /// recording). Asked for outright, as the shortcut handler keeps a sender
    /// of its own for as long as the process runs.
    Quit,
}

/// Results from the capture thread, drained by the UI.
pub enum Evt {
    /// Authoritative capture state: what runs now (clipping, recording,
    /// streaming, any of them). The UI syncs its own state to this so the two
    /// can never drift apart.
    State(capture::Running),
    /// A clip (or a recording's file) started finishing: the UI shows Saving
    /// until its `Saved` or `SaveError` arrives on this same channel, so a
    /// fast save can't race the request that started it.
    Saving,
    /// A clip or recording was written; for a clip, how long it took in seconds.
    Saved(PathBuf, Option<f64>),
    /// A clip or recording failed to finish: clears Saving and says why.
    SaveError(String),
    /// A screenshot is saved here, and was copied (or not).
    Shot(PathBuf, bool),
    Error(String),
    /// Something to tell that isn't a failed start or save.
    Notice(String),
}

/// For the signal handler: a way to stop the running capture and wait for its
/// file to be finished (destructors don't run on SIGTERM).
static STOP_HOOK: OnceLock<Mutex<Option<Sender<Cmd>>>> = OnceLock::new();

/// Stop capture and wait (up to `timeout`) until the recording is written.
pub fn stop_all_and_wait(timeout: Duration) {
    let Some(tx) = STOP_HOOK.get().and_then(|h| h.lock().ok()?.clone()) else { return };
    let (ack_tx, ack_rx) = std::sync::mpsc::channel();
    if tx.send(Cmd::StopAndAck(ack_tx)).is_ok() {
        let _ = ack_rx.recv_timeout(timeout);
    }
}

/// Saves a replay clip right from a shortcut's own event, without waiting for
/// the app's next frame: while a game covers the window, Windows can hold
/// those back for seconds, and the clip is of the moment it's asked for.
#[derive(Clone)]
pub struct QuickSave {
    tx: Sender<Cmd>,
    /// What's in focus, for the folder the clip goes in.
    games: crate::games::Tracker,
    /// While the replay buffer runs: how to save.
    armed: Arc<Mutex<Option<Armed>>>,
    /// While recording: the sound that says a moment's marked.
    marking: Arc<Mutex<Option<crate::settings::SaveSound>>>,
    /// Where screenshots can be taken: how.
    shot: Arc<Mutex<Option<ShotArmed>>>,
}

/// How a screenshot is taken: of what, into which library, as what.
#[derive(Clone, PartialEq)]
pub struct ShotArmed {
    pub video: capture::VideoSource,
    pub library: PathBuf,
    pub folder_per_game: bool,
    pub game_folders: std::collections::BTreeMap<String, String>,
    pub options: crate::screenshot::Options,
    pub sound: crate::settings::SaveSound,
}

/// How a clip is saved: in which library, sorted by game or not, and the
/// sound that says it's saved.
#[derive(Clone, PartialEq)]
pub struct Armed {
    pub library: PathBuf,
    pub folder_per_game: bool,
    pub game_folders: std::collections::BTreeMap<String, String>,
    pub sound: crate::settings::SaveSound,
}

impl QuickSave {
    /// Kept up to date by the app, every frame.
    pub fn arm(&self, to: Option<Armed>) {
        if let Ok(mut armed) = self.armed.lock()
            && *armed != to
        {
            *armed = to;
        }
    }

    /// Kept up to date by the app, every frame.
    pub fn arm_marking(&self, to: Option<crate::settings::SaveSound>) {
        if let Ok(mut armed) = self.marking.lock()
            && *armed != to
        {
            *armed = to;
        }
    }

    /// Kept up to date by the app, every frame.
    pub fn arm_screenshot(&self, to: Option<ShotArmed>) {
        if let Ok(mut armed) = self.shot.lock()
            && *armed != to
        {
            *armed = to;
        }
    }

    /// Take a screenshot now, into the folder of the game in focus. Whether
    /// it was asked for.
    pub fn screenshot(&self) -> bool {
        let Some(a) = self.shot.lock().ok().and_then(|a| a.clone()) else { return false };
        let game = self.games.focused().map(|(_, g)| g.name);
        let dir = crate::games::folder_for(&a.library, a.folder_per_game, &a.game_folders, game.as_deref());
        if self.tx.send(Cmd::Screenshot(dir, a.video, a.options)).is_err() {
            return false;
        }
        crate::sound::play_saved(&a.sound);
        true
    }

    /// Save a clip now, if clipping runs. Whether it was asked for. While
    /// recording, the moment's marked in the recording too (without
    /// clipping, only that: no clip, false).
    pub fn save(&self) -> bool {
        self.save_last(None)
    }

    /// As [`Self::save`], of the last `secs` (all that's kept when that's
    /// less), or all of it (`None`).
    pub fn save_last(&self, secs: Option<u32>) -> bool {
        let Some(a) = self.armed.lock().ok().and_then(|a| a.clone()) else {
            self.mark(true);
            return false;
        };
        let game = self.games.clip_game();
        let dir = crate::games::folder_for(&a.library, a.folder_per_game, &a.game_folders, game.as_deref());
        let mut details = self.games.clip_details();
        details.game = game;
        if self.tx.send(Cmd::SaveClip(dir, details, secs)).is_err() {
            return false;
        }
        crate::sound::play_saved(&a.sound);
        // The clip's sound says it for the mark too.
        self.mark(false);
        true
    }

    /// Mark this moment in the recording, if one runs (`sound`: saying so).
    /// Whether it was marked.
    fn mark(&self, sound: bool) -> bool {
        let Some(said) = self.marking.lock().ok().and_then(|s| s.clone()) else { return false };
        let marked = self.games.mark();
        if marked && sound {
            crate::sound::play_saved(&said);
        }
        marked
    }

    /// Mark this moment in the recording, saying so (a Stream Deck's Mark
    /// moment). Whether a recording runs to mark.
    pub fn mark_moment(&self) -> bool {
        self.mark(true)
    }
}

pub struct CaptureService {
    cmd_tx: Option<Sender<Cmd>>,
    evt_rx: Receiver<Evt>,
    thread: Option<thread::JoinHandle<()>>,
    in_flight: InFlight,
}

/// Starts and stops not answered yet. Each gets one `Evt::State`, in the
/// order they were sent, so only the answer to the last one says what runs
/// now: one to a start or stop that another has followed is out of date.
/// (Clipping that started at launch just as a session stopped it for a
/// recording showed clipping again, then nothing, then recording.)
#[derive(Default)]
struct InFlight(std::sync::atomic::AtomicU32);

impl InFlight {
    fn sent(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// An answer came: whether it's to the last one sent.
    fn replied(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let was = self.0.try_update(Relaxed, Relaxed, |n| Some(n.saturating_sub(1))).unwrap_or(0);
        was <= 1
    }
}

impl CaptureService {
    /// `live` carries per-source volume in and meters out while capturing.
    pub fn new(live: std::sync::Arc<capture::mixer::LiveAudio>) -> Self {
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<Cmd>();
        let (evt_tx, evt_rx) = std::sync::mpsc::channel::<Evt>();

        let _ = STOP_HOOK.get_or_init(|| Mutex::new(None)).lock().map(|mut h| *h = Some(cmd_tx.clone()));
        // A demo recording clips nothing: its stand-in hands over prepared clips.
        if crate::demo::on() {
            let thread = crate::demo::capture_thread(cmd_rx, evt_tx);
            return Self { cmd_tx: Some(cmd_tx), evt_rx, thread: Some(thread), in_flight: InFlight::default() };
        }
        let thread = thread::spawn(move || {
            // The backend lives entirely on this thread.
            let mut recorder = capture::default_recorder(live);
            while let Ok(cmd) = cmd_rx.recv() {
                match cmd {
                    Cmd::Start(mode, settings) => {
                        if let Err(e) = recorder.start(mode, &settings) {
                            log::error!("couldn't start {}: {e:#}", mode.words());
                            let why = describe(&e);
                            send(&evt_tx, Evt::Error(if mode == Mode::Stream { format!("Couldn't go live: {why}") } else { why }));
                        }
                        send(&evt_tx, Evt::State(recorder.running()));
                    }
                    // Save doesn't change capture state — still buffering afterwards.
                    // The clip's moment is taken now; it's written on its own
                    // thread, so this one is free for the next save at once.
                    Cmd::SaveClip(dir, details, secs) => {
                        // On this channel, before the work: every save has
                        // exactly one Saving followed by one Saved/SaveError.
                        send(&evt_tx, Evt::Saving);
                        match recorder.save_clip_of(&dir, secs) {
                            Ok(pending) => {
                                let evt_tx = evt_tx.clone();
                                let started = std::time::Instant::now();
                                thread::spawn(move || match deliver_clip(pending, details) {
                                    Ok(path) => {
                                        let took = started.elapsed().as_secs_f64();
                                        // Small clips are flushed before saying "Clip
                                        // saved"; big ones (a long replay can be ~1 GB)
                                        // flush in the background so the UI and the
                                        // next save aren't held up.
                                        const FLUSH_BEFORE_SAVED: u64 = 32 << 20;
                                        let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= FLUSH_BEFORE_SAVED);
                                        if small {
                                            if let Err(e) = sync_file(&path) {
                                                log::warn!("couldn't flush saved clip {}: {e}", path.display());
                                            }
                                        } else {
                                            sync_in_background(path.clone());
                                        }
                                        log::info!("clip saved: {} (ready in {:.0} ms)", path.display(), took * 1000.0);
                                        send(&evt_tx, Evt::Saved(path, Some(took)));
                                    }
                                    Err(e) => {
                                        log::error!("saving a clip failed after {:.0} ms: {e:#}", started.elapsed().as_secs_f64() * 1000.0);
                                        send(&evt_tx, Evt::SaveError(describe(&e)));
                                    }
                                });
                            }
                            Err(e) => {
                                log::error!("saving a clip failed: {e:#}");
                                send(&evt_tx, Evt::SaveError(describe(&e)));
                            }
                        }
                    },
                    // The picture's taken now; it's saved on a thread of its own.
                    Cmd::Screenshot(dir, video, options) => {
                        let taken = chrono::Local::now().naive_local();
                        match recorder.screenshot(&video) {
                            Ok(pending) => {
                                let evt_tx = evt_tx.clone();
                                thread::spawn(move || match pending.finish().map_err(|e| e.to_string()).and_then(|img| crate::screenshot::save(&img, &dir, taken, options)) {
                                    Ok((path, copied)) => {
                                        log::info!("screenshot saved: {}{}", path.display(), if copied { ", and copied" } else { "" });
                                        send(&evt_tx, Evt::Shot(path, copied));
                                    }
                                    Err(e) => {
                                        log::error!("taking a screenshot failed: {e}");
                                        send(&evt_tx, Evt::Notice(format!("Couldn't take the screenshot: {e}")));
                                    }
                                });
                            }
                            Err(e) => {
                                log::error!("taking a screenshot failed: {e:#}");
                                send(&evt_tx, Evt::Notice(format!("Couldn't take the screenshot: {}", describe(&e))));
                            }
                        }
                    }
                    Cmd::UpdateVideo(video) => {
                        if !recorder.update_video(&video) {
                            log::warn!("couldn't switch what's recorded while capturing: it's recorded from the next start");
                            send(&evt_tx, Evt::Notice("Couldn't switch what's recorded while capturing. Stop and start again to record it.".into()));
                        }
                    }
                    Cmd::ReplaySeconds(seconds) => recorder.set_replay_seconds(seconds),
                    Cmd::SetMic(id, device) => {
                        if !recorder.set_mic(&id, &device) {
                            log::warn!("couldn't switch the microphone of {id} while capturing");
                        }
                    }
                    Cmd::SetSources(sources) => {
                        if !recorder.set_sources(&sources) {
                            log::warn!("couldn't add or take out audio sources while capturing");
                        }
                    }
                    Cmd::SetBlend(looks, shape) => {
                        if !recorder.set_blend(looks, shape) {
                            log::warn!("couldn't change frame blending while capturing");
                        }
                    }
                    Cmd::Stop(mode, dir, details) => {
                        // Finishing a recording also holds the Saving state;
                        // send it on the same channel as its Saved/SaveError.
                        if mode == Mode::Record {
                            send(&evt_tx, Evt::Saving);
                        }
                        match recorder.stop(mode, dir.as_deref()) {
                            Ok(Some(path)) => {
                                let named = landed(path.clone(), details);
                                if named != path {
                                    log::info!("recording named after what happened in the game: {}", named.display());
                                }
                                send(&evt_tx, Evt::Saved(named, None));
                            }
                            Ok(None) if mode == Mode::Record => {
                                send(&evt_tx, Evt::SaveError("Recording failed — nothing was written".into()));
                            }
                            Ok(None) => {}
                            Err(e) => {
                                log::error!("stopping {} failed: {e:#}", mode.words());
                                if mode == Mode::Record {
                                    send(&evt_tx, Evt::SaveError(describe(&e)));
                                } else {
                                    send(&evt_tx, Evt::Error(describe(&e)));
                                }
                            }
                        }
                        send(&evt_tx, Evt::State(recorder.running()));
                    }
                    Cmd::StopAndAck(ack) => {
                        recorder.stop_all();
                        let _ = ack.send(());
                    }
                    Cmd::Quit => break,
                }
            }
        });

        Self { cmd_tx: Some(cmd_tx), evt_rx, thread: Some(thread), in_flight: InFlight::default() }
    }

    pub fn start(&self, mode: Mode, settings: EncodeSettings) {
        self.in_flight.sent();
        self.send(Cmd::Start(mode, Box::new(settings)));
    }
    /// A way to save a clip from another thread (a shortcut's).
    pub fn quick_save(&self, games: crate::games::Tracker) -> QuickSave {
        let tx = self.cmd_tx.clone().expect("the capture thread runs while the service lives");
        QuickSave { tx, games, armed: Default::default(), marking: Default::default(), shot: Default::default() }
    }

    /// Save the last `secs` as a clip (all that's kept for `None`).
    /// Ask the capture thread to save a clip; false when it isn't there to ask.
    pub fn save_clip(&self, dir: PathBuf, details: Details, secs: Option<u32>) -> bool {
        match &self.cmd_tx {
            Some(tx) => tx.send(Cmd::SaveClip(dir, details, secs)).is_ok(),
            None => false,
        }
    }
    pub fn screenshot(&self, dir: PathBuf, video: capture::VideoSource, options: crate::screenshot::Options) {
        self.send(Cmd::Screenshot(dir, video, options));
    }
    /// Stop `mode` (a recording into `dir`, named after `details`).
    pub fn stop(&self, mode: Mode, dir: Option<PathBuf>, details: Details) {
        self.in_flight.sent();
        self.send(Cmd::Stop(mode, dir, details));
    }
    pub fn set_blend(&self, looks: u32, shape: capture::BlendShape) {
        self.send(Cmd::SetBlend(looks, shape));
    }
    pub fn update_video(&self, video: capture::VideoSource) {
        self.send(Cmd::UpdateVideo(video));
    }
    pub fn set_mic(&self, id: String, device: String) {
        self.send(Cmd::SetMic(id, device));
    }
    pub fn set_sources(&self, sources: Vec<capture::sources::AudioSource>) {
        self.send(Cmd::SetSources(sources));
    }
    pub fn set_replay_seconds(&self, seconds: u32) {
        self.send(Cmd::ReplaySeconds(seconds));
    }

    fn send(&self, cmd: Cmd) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(cmd);
        }
    }

    /// Drain the next event, if any (non-blocking). A state that's out of
    /// date (see `InFlight`) is passed over.
    pub fn poll(&self) -> Option<Evt> {
        loop {
            match self.evt_rx.try_recv() {
                Ok(Evt::State(_)) if !self.in_flight.replied() => continue,
                Ok(evt) => return Some(evt),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return None,
            }
        }
    }
}

impl Drop for CaptureService {
    /// Quitting the app must stop capture: the thread exits its loop and drops
    /// the recorder (which finishes any recording), and we wait for that so the
    /// process doesn't exit mid-write.
    fn drop(&mut self) {
        let t = std::time::Instant::now();
        log::info!("quitting: stopping capture");
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(Cmd::Quit);
        }
        if let Some(hook) = STOP_HOOK.get() {
            let _ = hook.lock().map(|mut h| *h = None);
        }
        // Wait for the file to be finished, but never forever: a capture
        // thread that won't stop froze the app on quit (and kept an update
        // from installing). A recording is crash-safe up to its last second
        // anyway, and a replay buffer is only in memory.
        if let Some(thread) = self.thread.take() {
            let limit = std::time::Duration::from_secs(10);
            while !thread.is_finished() && t.elapsed() < limit {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if thread.is_finished() {
                let _ = thread.join();
                log::warn!("quitting: capture stopped ({} ms)", t.elapsed().as_millis());
            } else {
                log::warn!("quitting: capture didn't stop within {} s; quitting anyway", limit.as_secs());
            }
        }
    }
}

fn send(tx: &Sender<Evt>, evt: Evt) {
    let _ = tx.send(evt);
}

/// Finish a pending clip on its own thread. A panic anywhere in the final
/// probe/naming must still report a result, or Saving would stay up forever.
fn deliver_clip(pending: capture::PendingClip, details: Details) -> anyhow::Result<PathBuf> {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        pending.finish_partial().and_then(|(partial, out)| landed_partial(partial, out, details))
    }));
    match outcome {
        Ok(result) => result,
        Err(_) => Err(anyhow::anyhow!("saving the clip stopped unexpectedly; anything written is recovered on next launch")),
    }
}

/// Flush a saved file to disk.
fn sync_file(path: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new().write(true).open(path)?.sync_all()
}

/// Flush a large saved file to disk off the saving path, so "Clip saved" and
/// the next save aren't held up by a slow flush. Small clips are flushed
/// before `Saved` is sent (see `FLUSH_BEFORE_SAVED`).
fn sync_in_background(path: PathBuf) {
    let _ = thread::Builder::new().name("clip-sync".into()).spawn(move || {
        if let Err(e) = sync_file(&path) {
            log::warn!("couldn't flush saved clip {}: {e}", path.display());
        }
    });
}

/// A just-written clip still at its hidden partial path: probe it there,
/// choose its automatic name and move it into the library in one rename (on
/// Windows a second rename is another chance for a scanner to hold it open).
fn landed_partial(partial: PathBuf, out: PathBuf, details: Details) -> anyhow::Result<PathBuf> {
    let info = media::probe(&partial).ok();
    let duration = info.as_ref().map(|i| i.duration);
    let target = auto_target(&out, &details, duration);
    let path = if target != out {
        match place_new_file(&partial, &target) {
            Ok(()) => target,
            Err(e) => {
                log::warn!("couldn't name {} after the game: {e}", out.display());
                match place_new_file(&partial, &out) {
                    Ok(()) => out,
                    Err(e2) => {
                        return Err(anyhow::anyhow!(
                            "couldn't finish saving the clip (kept at {}): {e2}",
                            partial.display()
                        ));
                    }
                }
            }
        }
    } else {
        match place_new_file(&partial, &out) {
            Ok(()) => out,
            Err(e) => return Err(anyhow::anyhow!("couldn't finish saving the clip (kept at {}): {e}", partial.display())),
        }
    };
    keep_moments(&path, &details, info.as_ref());
    Ok(path)
}

/// Move a freshly written file into place: retry a rename while a scanner or
/// indexer holds it, then fall back to a *new* copy only when the rename hit
/// a lock or a cross-device move. Never overwrite an existing clip, and clean
/// up a copy that fails part way.
fn place_new_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match rename_new_file(from, to) {
        Ok(()) => Ok(()),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::CrossesDevices) => {
            copy_new_file(from, to).map_err(|copy_err| {
                std::io::Error::new(e.kind(), format!("rename failed ({e}); copy failed ({copy_err})"))
            })
        }
        Err(e) => Err(e),
    }
}

/// Copy `from` to a destination that must not exist yet; partial copies are
/// removed. `create_new` refuses to replace another clip.
fn copy_new_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut src = std::fs::File::open(from)?;
    let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let copied = std::io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all());
    drop(dst);
    drop(src);
    match copied {
        Ok(_) => {
            let _ = std::fs::remove_file(from);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(to);
            Err(e)
        }
    }
}

/// Rename with a retry while an antivirus scan or search indexer holds it.
/// Refuses to replace an existing file.
fn rename_new_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        if to.exists() {
            return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "the target already exists"));
        }
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if std::time::Instant::now() < deadline && e.kind() == std::io::ErrorKind::PermissionDenied => {
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    }
}

/// The place a just-saved clip should have: its automatic name when there is
/// one and the name is free, else its timestamp path unchanged.
fn auto_target(path: &Path, details: &Details, duration: Option<f64>) -> PathBuf {
    let game = details.game.clone().or_else(|| {
        let lib = crate::store::library_of(path);
        let dir = path.parent()?;
        if dir == lib {
            Some("Desktop".to_owned())
        } else {
            dir.file_name().map(|n| n.to_string_lossy().into_owned())
        }
    });
    let Some(stem) = crate::clips::auto_stem(game.as_deref(), details.summary.as_deref(), duration) else { return path.to_path_buf() };
    let Some(ext) = path.extension().map(|e| e.to_string_lossy().into_owned()) else { return path.to_path_buf() };
    let Some(dir) = path.parent() else { return path.to_path_buf() };
    crate::clips::free_path(dir, &format!("{stem}.{ext}"))
}

/// Keep a saved clip's marks and moments with its final name.
fn keep_moments(path: &Path, details: &Details, info: Option<&media::ClipInfo>) {
    let markers = if details.marks.is_empty() {
        Vec::new()
    } else {
        match info {
            Some(info) => crate::moments::marks_at(info.duration, &details.marks),
            None => match media::probe(path) {
                Ok(info) => crate::moments::marks_at(info.duration, &details.marks),
                Err(e) => {
                    log::warn!("couldn't place the marks in {}: {e:#}", path.display());
                    Vec::new()
                }
            },
        }
    };
    if !details.moments.is_empty() || !markers.is_empty() {
        crate::moments::keep(path, &details.moments, &markers);
    }
}

/// A just-saved clip: named after its game and what happened in it (or, with
/// no event, the game and the clip's length), its moments kept with it.
pub(crate) fn landed(path: PathBuf, details: Details) -> PathBuf {
    let info = media::probe(&path).ok();
    let duration = info.as_ref().map(|i| i.duration);
    let to = auto_target(&path, &details, duration);
    let path = if to != path {
        match place_new_file(&path, &to) {
            Ok(()) => to,
            Err(e) => {
                log::warn!("couldn't name {} after the game: {e}", path.display());
                path
            }
        }
    } else {
        path
    };
    keep_moments(&path, &details, info.as_ref());
    path
}

/// A capture error as the user should read it. Running out of disk space
/// otherwise shows as just "couldn't finish <hidden file>": the cause is deep
/// in the chain, so look for it there and say it plainly.
fn describe(e: &anyhow::Error) -> String {
    let full = e.chain().filter_map(|c| c.downcast_ref::<std::io::Error>()).any(|io| {
        matches!(io.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded)
    });
    if full { "Your disk is full. Free up some space and try again.".to_owned() } else { e.to_string() }
}

#[cfg(test)]
mod tests {
    use anyhow::Context;

    /// A full disk deep in the chain is what the user is told, not the outer context.
    #[test]
    fn full_disk_is_said_plainly() {
        let io = std::io::Error::from(std::io::ErrorKind::StorageFull);
        let e = Err::<(), _>(io).context(r"couldn't finish E:\.clip.mp4").unwrap_err();
        assert_eq!(super::describe(&e), "Your disk is full. Free up some space and try again.");
        assert_eq!(super::describe(&anyhow::anyhow!("nothing was recorded")), "nothing was recorded");
    }

    /// The copy fallback never overwrites an existing clip; a failed copy
    /// leaves no truncated file at the destination.
    #[test]
    fn copy_fallback_never_replaces_an_existing_clip() {
        let dir = std::env::temp_dir().join(format!("nitroclip-place-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from.mp4"), dir.join("to.mp4"));
        std::fs::write(&from, b"new clip").unwrap();
        std::fs::write(&to, b"older clip").unwrap();
        let err = super::copy_new_file(&from, &to).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).unwrap(), b"older clip", "the existing clip is untouched");
        assert_eq!(std::fs::read(&from).unwrap(), b"new clip");
        // A real copy leaves the data at the destination and removes the source.
        let fresh = dir.join("fresh.mp4");
        super::copy_new_file(&from, &fresh).unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"new clip");
        assert!(!from.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A clip finishes at its hidden partial path and is moved once, straight
    /// to its automatic name instead of being renamed twice.
    #[test]
    fn a_partial_clip_is_named_and_moved_once() {
        let root = std::env::temp_dir().join(format!("nitroclip-partial-{}", uuid::Uuid::new_v4()));
        let lib = root.join("lib");
        let dir = lib.join("Game");
        let writing = dir.join(".writing");
        std::fs::create_dir_all(&writing).unwrap();
        let partial = writing.join("clip_2026-01-01_00-00-00.mp4");
        let out = dir.join("clip_2026-01-01_00-00-00.mp4");
        std::fs::write(&partial, b"clip bytes").unwrap();
        let details = super::Details { game: Some("Game".into()), summary: Some("1 kill".into()), moments: Vec::new(), marks: Vec::new() };
        let landed = super::landed_partial(partial.clone(), out.clone(), details).unwrap();
        assert!(!partial.exists());
        assert!(!out.exists(), "the timestamp name is skipped when the automatic one is free");
        assert_eq!(landed.parent(), Some(dir.as_path()));
        let name = landed.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("Game - 1 kill · ") && name.ends_with(".mp4"), "{name}");
        assert_eq!(std::fs::read(&landed).unwrap(), b"clip bytes");
        // No event details or length known: it keeps its timestamp path.
        let partial2 = writing.join("clip_2026-01-01_00-00-01.mp4");
        let out2 = dir.join("clip_2026-01-01_00-00-01.mp4");
        std::fs::write(&partial2, b"second").unwrap();
        let no_name = super::landed_partial(partial2.clone(), out2.clone(), super::Details::default()).unwrap();
        assert_eq!(no_name, out2);
        assert!(!partial2.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Clipping started at launch, then stopped for a recording right away:
    /// only the recording's reply says what runs.
    #[test]
    fn only_the_last_reply_counts() {
        let f = super::InFlight::default();
        f.sent(); // start clipping
        f.sent(); // stop it
        f.sent(); // start recording
        assert!(!f.replied(), "clipping started: out of date");
        assert!(!f.replied(), "clipping stopped: out of date");
        assert!(f.replied(), "recording started");
        f.sent();
        assert!(f.replied());
        // A reply nothing was sent for (never expected) still counts.
        assert!(f.replied());
    }
}
