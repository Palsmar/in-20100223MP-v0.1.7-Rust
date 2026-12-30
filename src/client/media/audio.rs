use super::{
    library::{self, Pcm, Resource},
    openal::{Buffer, Output, Source},
    worker,
};
use glam::Vec3;
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Listener {
    pub eye: Vec3,
    pub look: Vec3,
    pub sound: bool,
    pub music: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Effect {
    pub pos: Option<Vec3>,
    pub volume: f32,
    pub pitch: f32,
}

pub(super) enum Command {
    Listen(Listener),
    Effect(String, Effect),
    Voice(i32, Vec<i16>, Option<Vec3>, f32),
}

struct Pool {
    ready: Vec<Rc<Buffer>>,
    unloaded: Vec<Resource>,
    loading: bool,
    waiting: Option<(Instant, Effect)>,
}

struct Effects {
    pools: HashMap<String, Pool>,
    load: SyncSender<(String, Resource)>,
    loaded: Receiver<(String, Option<Pcm>)>,
    sources: Vec<Source>,
    next: usize,
}

// SoundPool chooses a different variant independently on every play. Keep
// this randomness independent of the client/world generation RNG.
fn choose(n: usize) -> usize {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (t.as_nanos() as u64)
        .wrapping_mul(0x9e3779b97f4a7c15)
        .rotate_left(17) as usize
        % n
}

impl Effects {
    fn new() -> Self {
        let pools = library::effects()
            .into_iter()
            .map(|(key, unloaded)| {
                (
                    key,
                    Pool {
                        ready: Vec::new(),
                        unloaded,
                        loading: false,
                        waiting: None,
                    },
                )
            })
            .collect();
        let (load, requests) = mpsc::sync_channel::<(String, Resource)>(32);
        let requests = Arc::new(Mutex::new(requests));
        let (done, loaded) = mpsc::sync_channel(4);
        for _ in 0..2 {
            let requests = requests.clone();
            let done = done.clone();
            worker("effects", move || loop {
                let request = requests.lock().unwrap().recv();
                let Ok((key, file)) = request else {
                    break;
                };
                if done.send((key, library::effect(file))).is_err() {
                    break;
                }
            });
        }
        Self {
            pools,
            load,
            loaded,
            sources: Vec::new(),
            next: 0,
        }
    }

    fn request(&mut self, output: &Rc<Output>, name: String, effect: Effect) {
        let Some(pool) = self.pools.get_mut(&name) else {
            return;
        };
        let count = pool.ready.len() + pool.unloaded.len();
        if count == 0 && !pool.loading {
            return;
        }
        let choice = choose(count.max(1));
        if !pool.loading && choice >= pool.ready.len() {
            let file = pool.unloaded.swap_remove(choice - pool.ready.len());
            match self.load.try_send((name, file)) {
                Ok(()) => pool.loading = true,
                Err(mpsc::TrySendError::Full((_, file))) => pool.unloaded.push(file),
                Err(mpsc::TrySendError::Disconnected(_)) => return,
            }
        }
        if pool.ready.is_empty() {
            // Coalesce footsteps while the first sample arrives. Don't replay
            // a burst of old sounds after slow network or disk access.
            pool.waiting = Some((Instant::now(), effect));
        } else {
            let buffer = pool.ready[choice % pool.ready.len()].clone();
            self.play(output, buffer, effect);
        }
    }

    fn pump(&mut self, output: &Rc<Output>) {
        while let Ok((name, pcm)) = self.loaded.try_recv() {
            let pool = self.pools.get_mut(&name).unwrap();
            pool.loading = false;
            if let Some(buffer) = pcm.and_then(|p| output.buffer(&p)) {
                let buffer = Rc::new(buffer);
                pool.ready.push(buffer.clone());
                if let Some((_, effect)) = pool
                    .waiting
                    .take()
                    .filter(|(t, _)| t.elapsed() < Duration::from_secs(2))
                {
                    self.play(output, buffer, effect);
                }
            } else if let Some((_, effect)) = pool
                .waiting
                .take()
                .filter(|(t, _)| t.elapsed() < Duration::from_secs(2))
            {
                self.request(output, name, effect);
            }
        }
    }

    fn stop(&mut self) {
        self.sources.clear();
        self.next = 0;
        for pool in self.pools.values_mut() {
            pool.waiting = None;
        }
    }

    fn play(&mut self, output: &Rc<Output>, buffer: Rc<Buffer>, e: Effect) {
        let index = if let Some(i) = self.sources.iter().position(|s| !s.playing()) {
            i
        } else if self.sources.len() < 28 {
            let Some(source) = output.source() else {
                return;
            };
            self.sources.push(source);
            self.sources.len() - 1
        } else {
            let i = self.next;
            self.next = (i + 1) % self.sources.len();
            i
        };
        let source = &mut self.sources[index];
        if e.pos.is_some() {
            source.position(
                e.pos,
                16.0 * e.volume.max(1.0),
                e.volume.min(1.0),
                e.pitch.clamp(0.5, 2.0),
            );
        } else {
            source.position(None, 1.0, 0.25, 1.0);
        }
        source.play(buffer);
    }
}

struct Track {
    source: Source,
    stream: Receiver<Pcm>,
    index: usize,
    started: bool,
}

struct Music {
    tracks: Vec<Resource>,
    current: Option<Track>,
}

impl Music {
    fn pump(&mut self, output: &Rc<Output>) {
        if self.tracks.is_empty() {
            return;
        }
        if self.current.is_none() {
            let Some(source) = output.source() else {
                return;
            };
            let index = choose(self.tracks.len());
            let stream = library::music_stream(self.tracks[index].clone());
            source.position(None, 1.0, 1.0, 1.0);
            self.current = Some(Track {
                source,
                stream,
                index,
                started: false,
            });
        }
        let track = self.current.as_mut().unwrap();
        while track.source.queued() < 4 {
            match track.stream.try_recv() {
                Ok(pcm) if track.source.enqueue(&pcm) => track.started = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) if track.source.playing() => break,
                end => {
                    if !track.started || end.is_ok() {
                        let rejected = self.tracks.swap_remove(track.index);
                        if self.tracks.is_empty() && matches!(rejected, Resource::File(_)) {
                            self.tracks.extend(library::bundled_music());
                        }
                    }
                    self.current = None;
                    break;
                }
            }
        }
    }
}

pub(super) fn run(commands: Receiver<Command>) {
    let Some(output) = Output::open() else {
        eprintln!("OpenAL playback unavailable; continuing without sound");
        return;
    };
    let mut effects = Effects::new();
    let mut music = Music {
        tracks: library::music_files(),
        current: None,
    };
    let mut voices: HashMap<i32, (Source, Instant)> = HashMap::new();
    let mut sound_on = false;
    let mut music_on = false;
    loop {
        match commands.recv_timeout(Duration::from_millis(12)) {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => (),
            Ok(Command::Listen(state)) => {
                output.listen(state.eye, state.look);
                if sound_on && !state.sound {
                    voices.clear();
                    effects.stop();
                }
                if !state.music {
                    music.current = None;
                }
                sound_on = state.sound;
                music_on = state.music;
            }
            Ok(Command::Effect(name, effect)) => {
                if sound_on {
                    effects.request(&output, name, effect);
                }
            }
            Ok(Command::Voice(id, data, pos, volume)) => {
                if sound_on && (voices.len() < 32 || voices.contains_key(&id)) {
                    let (source, last) = match voices.entry(id) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            let Some(source) = output.source() else {
                                continue;
                            };
                            e.insert((source, Instant::now()))
                        }
                    };
                    *last = Instant::now();
                    source.position(pos, 32.0, volume.clamp(0.0, 2.0), 1.0);
                    if source.queued() < 6 {
                        source.enqueue(&Pcm {
                            rate: 16000,
                            channels: 1,
                            data,
                        });
                    }
                }
            }
        }
        voices.retain(|_, (_, last)| last.elapsed() < Duration::from_secs(2));
        effects.pump(&output);
        if music_on {
            music.pump(&output);
        }
    }
}
