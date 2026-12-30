//! OpenAL 1.1 ABI. Device handles, the current context and AL objects never
//! cross threads. Keep the dynamic library loaded until the last handle dies.
use super::library::Pcm;
use glam::Vec3;
use libloading::Library;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    ptr::{null, null_mut},
    rc::Rc,
    sync::{
        mpsc::{Receiver, RecvTimeoutError, SyncSender},
        OnceLock,
    },
    time::Duration,
};

type Handle = *mut c_void;
const MONO16: i32 = 0x1101;
const STEREO16: i32 = 0x1103;
const POSITION: i32 = 0x1004;
const SOURCE_STATE: i32 = 0x1010;
const PLAYING: i32 = 0x1012;
const PROCESSED: i32 = 0x1016;
const BUFFER: i32 = 0x1009;
const CAPTURE_DEVICES: i32 = 0x310;
const CAPTURE_SAMPLES: i32 = 0x312;

#[cfg(windows)]
fn library() -> Option<Library> {
    use std::{env, path::PathBuf};

    // Playback and capture start concurrently. Extract once, outside the
    // working directory, and never search PATH for the DLL. An explicit
    // absolute path allows replacing the bundled LGPL OpenAL Soft runtime.
    static DLL: std::sync::LazyLock<Option<PathBuf>> = std::sync::LazyLock::new(|| {
        if let Some(file) = env::var_os("INDEV_OPENAL_DLL") {
            return PathBuf::from(file).canonicalize().ok();
        }
        let data = include_bytes!("../../../assets/windows/OpenAL32.dll");
        let path = PathBuf::from(env::var_os("LOCALAPPDATA")?)
            .join("Indev")
            .join("OpenAL-Soft-1.24.3-x64.dll");
        if !path.is_absolute() {
            return None;
        }
        let matches = || super::local(&path, data.len()).as_deref() == Some(data.as_slice());
        if !matches() {
            super::cache(&path, data);
            if !matches() {
                return None;
            }
        }
        Some(path)
    });
    // SAFETY: absolute path to the embedded OpenAL runtime or a user override.
    unsafe { Library::new(DLL.as_ref()?).ok() }
}

#[cfg(not(windows))]
fn library() -> Option<Library> {
    let choices: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/System/Library/Frameworks/OpenAL.framework/OpenAL",
            "libopenal.1.dylib",
        ]
    } else {
        &["libopenal.so.1", "libopenal.so"]
    };
    // SAFETY: Load the system's OpenAL runtime with its standard ABI.
    choices
        .iter()
        .find_map(|name| unsafe { Library::new(name).ok() })
}

macro_rules! api {
    ($name:ident { $($symbol:ident($($arg:ty),*) $(-> $ret:ty)?;)* }) => {
        #[allow(non_snake_case)]
        struct $name {
            $($symbol: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _library: Library,
        }
        impl $name {
            fn load() -> Option<Self> {
                let lib = library()?;
                // SAFETY: Each symbol has the signature from al.h or alc.h;
                // the library is owned by the table for the pointers' lifetime.
                unsafe { Some(Self {
                    $($symbol: *lib.get(concat!(stringify!($symbol), "\0").as_bytes()).ok()?,)*
                    _library: lib,
                }) }
            }
        }
    };
}

api!(Al {
    alcOpenDevice(*const c_char) -> Handle;
    alcCloseDevice(Handle) -> i8;
    alcCreateContext(Handle, *const i32) -> Handle;
    alcMakeContextCurrent(Handle) -> i8;
    alcDestroyContext(Handle);
    alGetError() -> i32;
    alDistanceModel(i32);
    alListener3f(i32, f32, f32, f32);
    alListenerfv(i32, *const f32);
    alGenBuffers(i32, *mut u32);
    alDeleteBuffers(i32, *const u32);
    alBufferData(u32, i32, *const c_void, i32, i32);
    alGenSources(i32, *mut u32);
    alDeleteSources(i32, *const u32);
    alSourcePlay(u32);
    alSourceStop(u32);
    alSourcei(u32, i32, i32);
    alSourcef(u32, i32, f32);
    alSource3f(u32, i32, f32, f32, f32);
    alGetSourcei(u32, i32, *mut i32);
    alSourceQueueBuffers(u32, i32, *const u32);
    alSourceUnqueueBuffers(u32, i32, *mut u32);
});

pub(super) struct Output {
    al: Al,
    device: Handle,
    context: Handle,
}

impl Output {
    pub fn open() -> Option<Rc<Self>> {
        let al = Al::load()?;
        // SAFETY: null selects the default device/context options. Close any
        // successfully created handles in reverse order on partial failure.
        unsafe {
            let device = (al.alcOpenDevice)(null());
            if device.is_null() {
                return None;
            }
            let context = (al.alcCreateContext)(device, null());
            if context.is_null() || (al.alcMakeContextCurrent)(context) == 0 {
                if !context.is_null() {
                    (al.alcDestroyContext)(context);
                }
                (al.alcCloseDevice)(device);
                return None;
            }
            (al.alDistanceModel)(0xD004); // AL_LINEAR_DISTANCE_CLAMPED
            Some(Rc::new(Self {
                al,
                device,
                context,
            }))
        }
    }

    pub fn listen(&self, eye: Vec3, look: Vec3) {
        let forward = look.try_normalize().unwrap_or(Vec3::Z);
        let right = forward.cross(Vec3::Y).try_normalize().unwrap_or(-Vec3::X);
        let up = right.cross(forward);
        let orientation = [forward.x, forward.y, forward.z, up.x, up.y, up.z];
        // SAFETY: AL_ORIENTATION reads exactly six floats during the call.
        unsafe {
            (self.al.alListener3f)(POSITION, eye.x, eye.y, eye.z);
            (self.al.alListenerfv)(0x100F, orientation.as_ptr());
        }
    }

    pub fn source(self: &Rc<Self>) -> Option<Source> {
        let mut id = 0;
        unsafe {
            (self.al.alGenSources)(1, &mut id);
        }
        (id != 0).then(|| Source {
            output: self.clone(),
            id,
            bound: None,
            buffers: Vec::new(),
            free: Vec::new(),
        })
    }

    pub fn buffer(self: &Rc<Self>, pcm: &Pcm) -> Option<Buffer> {
        let mut id = 0;
        unsafe {
            (self.al.alGenBuffers)(1, &mut id);
        }
        if id == 0 {
            return None;
        }
        let buffer = Buffer {
            output: self.clone(),
            id,
        };
        self.upload(id, pcm).then_some(buffer)
    }

    fn upload(&self, id: u32, pcm: &Pcm) -> bool {
        let format = if pcm.channels == 1 { MONO16 } else { STEREO16 };
        let bytes = std::mem::size_of_val(pcm.data.as_slice());
        // SAFETY: PCM always owns complete native-endian i16 frames. OpenAL
        // copies them before returning; effects and stream chunks are bounded.
        unsafe {
            (self.al.alGetError)();
            (self.al.alBufferData)(
                id,
                format,
                pcm.data.as_ptr().cast(),
                bytes as i32,
                pcm.rate as i32,
            );
            (self.al.alGetError)() == 0
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: Rc keeps the context alive until all sources and buffers are gone.
        unsafe {
            (self.al.alcMakeContextCurrent)(null_mut());
            (self.al.alcDestroyContext)(self.context);
            (self.al.alcCloseDevice)(self.device);
        }
    }
}

pub(super) struct Buffer {
    output: Rc<Output>,
    id: u32,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe {
            (self.output.al.alDeleteBuffers)(1, &self.id);
        }
    }
}

pub(super) struct Source {
    output: Rc<Output>,
    id: u32,
    // One static effect or a pool of recyclable streaming buffers. Source
    // deletion detaches them before their Rust owners release any AL buffers.
    bound: Option<Rc<Buffer>>,
    buffers: Vec<Buffer>,
    free: Vec<u32>,
}

impl Source {
    pub fn position(&self, pos: Option<Vec3>, range: f32, gain: f32, pitch: f32) {
        let al = &self.output.al;
        let p = pos.unwrap_or(Vec3::ZERO);
        unsafe {
            (al.alSourcei)(self.id, 0x202, pos.is_none() as i32); // SOURCE_RELATIVE
            (al.alSource3f)(self.id, POSITION, p.x, p.y, p.z);
            (al.alSourcef)(self.id, 0x1020, 0.0); // REFERENCE_DISTANCE
            (al.alSourcef)(self.id, 0x1023, range); // MAX_DISTANCE
            (al.alSourcef)(self.id, 0x100A, gain); // GAIN
            (al.alSourcef)(self.id, 0x1003, pitch); // PITCH
        }
    }

    fn query(&self, prop: i32) -> i32 {
        let mut value = 0;
        unsafe {
            (self.output.al.alGetSourcei)(self.id, prop, &mut value);
        }
        value
    }

    pub fn playing(&self) -> bool {
        self.query(SOURCE_STATE) == PLAYING
    }

    pub fn play(&mut self, buffer: Rc<Buffer>) {
        let al = &self.output.al;
        unsafe {
            (al.alSourceStop)(self.id);
            (al.alSourcei)(self.id, BUFFER, buffer.id as i32);
            (al.alSourcePlay)(self.id);
        }
        self.bound = Some(buffer);
    }

    pub fn queued(&mut self) -> usize {
        let al = &self.output.al;
        for _ in 0..self.query(PROCESSED) {
            let mut id = 0;
            unsafe {
                (al.alSourceUnqueueBuffers)(self.id, 1, &mut id);
            }
            if id == 0 {
                break;
            }
            self.free.push(id);
        }
        self.buffers.len() - self.free.len()
    }

    pub fn enqueue(&mut self, pcm: &Pcm) -> bool {
        let id = if let Some(id) = self.free.pop() {
            if !self.output.upload(id, pcm) {
                self.free.push(id);
                return false;
            }
            id
        } else if let Some(buf) = self.output.buffer(pcm) {
            let id = buf.id;
            self.buffers.push(buf);
            id
        } else {
            return false;
        };
        let al = &self.output.al;
        unsafe {
            (al.alSourceQueueBuffers)(self.id, 1, &id);
            if (al.alGetError)() != 0 {
                self.free.push(id);
                return false;
            }
            if !self.playing() {
                (al.alSourcePlay)(self.id);
            }
        }
        true
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        unsafe {
            (self.output.al.alDeleteSources)(1, &self.id);
        }
    }
}

api!(Input {
    alcGetString(Handle, i32) -> *const c_char;
    alcGetIntegerv(Handle, i32, i32, *mut i32);
    alcCaptureOpenDevice(*const c_char, u32, i32, i32) -> Handle;
    alcCaptureCloseDevice(Handle) -> i8;
    alcCaptureStart(Handle);
    alcCaptureStop(Handle);
    alcCaptureSamples(Handle, *mut c_void, i32);
});

impl Input {
    fn devices(&self) -> Vec<CString> {
        let mut names = Vec::new();
        // SAFETY: The OpenAL capture device list is a sequence of NUL-terminated
        // names ending in an empty name. Copy it before opening any device.
        unsafe {
            let mut p = (self.alcGetString)(null_mut(), CAPTURE_DEVICES);
            while !p.is_null() && *p != 0 {
                let name = CStr::from_ptr(p);
                names.push(name.to_owned());
                p = p.add(name.to_bytes_with_nul().len());
            }
        }
        names
    }
}

pub(super) struct Capture {
    pub device: usize,
    pub send: SyncSender<Box<[i16; 512]>>,
}

pub(super) fn capture(control: Receiver<Option<Capture>>, list: &OnceLock<Vec<String>>) {
    let Some(input) = Input::load() else {
        return;
    };
    let names = input.devices();
    let _ = list.set(
        names
            .iter()
            .map(|n| n.to_string_lossy().into_owned())
            .collect(),
    );
    let mut request = control.recv();
    while let Ok(next) = request {
        let Some(session) = next else {
            request = control.recv();
            continue;
        };
        // A disabled or changed selection supersedes pending work, including
        // while devices were enumerating. Never fall back to another microphone.
        if let Ok(newer) = control.try_recv() {
            request = Ok(newer);
            continue;
        }
        let name = if session.device == 0 {
            null()
        } else if let Some(s) = names.get(session.device - 1) {
            s.as_ptr()
        } else {
            request = control.recv();
            continue;
        };
        let device = unsafe { (input.alcCaptureOpenDevice)(name, 16000, MONO16, 4096) };
        if device.is_null() {
            eprintln!("Unable to open the selected microphone");
            request = control.recv();
            continue;
        }
        unsafe {
            (input.alcCaptureStart)(device);
        }
        let next = loop {
            match control.recv_timeout(Duration::from_millis(5)) {
                Err(RecvTimeoutError::Timeout) => (),
                next => break next,
            }
            let mut available = 0;
            unsafe {
                (input.alcGetIntegerv)(device, CAPTURE_SAMPLES, 1, &mut available);
            }
            if available >= 512 {
                let mut frame = Box::new([0i16; 512]);
                // SAFETY: device format is mono signed 16-bit. 512 frames fit
                // exactly and the driver reports that many samples ready.
                unsafe {
                    (input.alcCaptureSamples)(device, frame.as_mut_ptr().cast(), 512);
                }
                let _ = session.send.try_send(frame);
            }
        };
        unsafe {
            (input.alcCaptureStop)(device);
            (input.alcCaptureCloseDevice)(device);
        }
        match next {
            Ok(options) => request = Ok(options),
            Err(_) => break,
        }
    }
}
