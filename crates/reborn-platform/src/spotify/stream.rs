//! librespot's sound for the decoder. librespot (`--backend pipe`) writes 44.1 kHz 16-bit stereo
//! PCM into a FIFO; a worker reads it and writes a WAV stream into a pipe the decoder reads, as
//! FM's `arecord` does. librespot closes the FIFO between songs or when paused; the worker then
//! waits for it to open again, so one stream lasts as long as Spotify plays here.
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const FIFO: &str = "/run/reborn/spotify.pcm";
pub const RATE: u32 = 44_100;

/// Bits per sample in the FIFO: librespot writes 16; Soloist's PulseAudio (Y2Linux
/// `soloist.pa`) writes 32, so 24-bit lossless songs pass whole.
pub fn bits() -> u16 {
    if super::speaker::soloist() {
        32
    } else {
        16
    }
}

pub fn fifo() -> PathBuf {
    std::env::var("REBORN_SPOTIFY_FIFO")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FIFO))
}

/// A WAV head for a stream of unknown length (sizes at their maximum, as `arecord` writes).
pub fn wav_header(rate: u32, channels: u16, bits: u16) -> [u8; 44] {
    let block = channels * bits / 8;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * u32::from(block)).to_le_bytes());
    h[32..34].copy_from_slice(&block.to_le_bytes());
    h[34..36].copy_from_slice(&bits.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    h
}

/// Make the FIFO if it is missing (Y2Linux's service makes it at boot).
pub fn ensure_fifo(path: &Path) -> io::Result<()> {
    match std::fs::metadata(path) {
        Ok(m) if m.file_type().is_fifo() => return Ok(()),
        Ok(_) => return Err(io::Error::other("Spotify's sound path is not a FIFO")),
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        Err(_) => {}
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| io::Error::other("NUL in path"))?;
    // SAFETY: a valid NUL-terminated path; mkfifo does not keep the pointer.
    if unsafe { libc::mkfifo(name.as_ptr(), 0o660) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The one reader of the FIFO, for the life of the player once Spotify played: librespot never
/// finds the FIFO without a reader (its write would fail and the service restart), and what it
/// writes while no `Stream` listens (the moments before Spotify pauses) is dropped.
struct Keeper {
    /// The decoder's pipe, the stream's number and its frame size (bytes), while a `Stream`
    /// listens; a new one starts at a frame's start.
    out: Mutex<Option<(u64, File, usize, bool)>>,
    next: AtomicU64,
}

static KEEPERS: Mutex<Vec<(PathBuf, &'static Keeper)>> = Mutex::new(vec![]);

fn keeper(path: &Path) -> io::Result<&'static Keeper> {
    let mut all = KEEPERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, k)) = all.iter().find(|(p, _)| p == path) {
        return Ok(k);
    }
    ensure_fifo(path)?;
    // Read and write: the FIFO then always has a writer (this end), so a read never sees
    // end-of-file between librespot's songs.
    let fifo = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    // SAFETY: as above, on the FIFO just opened.
    unsafe { libc::fcntl(fifo.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20) };
    let k: &'static Keeper = Box::leak(Box::new(Keeper {
        out: Mutex::new(None),
        next: AtomicU64::new(1),
    }));
    std::thread::Builder::new()
        .name("spotify-pcm".into())
        .spawn(move || pump(fifo, k))?;
    all.push((path.to_owned(), k));
    Ok(k)
}

/// Bytes waiting in a pipe and its size, for its write end (`FIONREAD`, `F_GETPIPE_SZ`).
fn pipe_room(file: &File) -> Option<usize> {
    let fd = file.as_raw_fd();
    let mut queued: libc::c_int = 0;
    // SAFETY: FIONREAD writes one int through the pointer; F_GETPIPE_SZ takes no argument.
    let (got, size) = unsafe {
        (
            libc::ioctl(fd, libc::FIONREAD, &mut queued),
            libc::fcntl(fd, libc::F_GETPIPE_SZ),
        )
    };
    (got == 0 && size > 0).then(|| (size as usize).saturating_sub(queued.max(0) as usize))
}

/// Always drain the FIFO: a writer that finds it full stalls (Soloist's PulseAudio froze the
/// song for seconds at a time when the decoder was slow to read, test of Update 7). What the
/// decoder has no room for is dropped, whole frames at a time, so the stream stays aligned.
fn pump(mut fifo: File, k: &Keeper) {
    let mut buffer = vec![0u8; 16 * 1024];
    // Bytes read so far: where frames start (the writers write whole frames from the start).
    let mut total: u64 = 0;
    // Bytes read for the decoder but not yet a whole frame.
    let mut carry: Vec<u8> = Vec::with_capacity(64);
    loop {
        match fifo.read(&mut buffer) {
            Ok(0) => std::thread::sleep(Duration::from_millis(10)),
            Ok(n) => {
                let before = total;
                total += n as u64;
                let mut out = k.out.lock().unwrap_or_else(|e| e.into_inner());
                let Some((_, file, frame, fresh)) = out.as_mut() else {
                    carry.clear();
                    continue;
                };
                let frame = *frame;
                let skip = if *fresh {
                    carry.clear();
                    let f = frame as u64;
                    ((f - before % f) % f).min(n as u64) as usize
                } else {
                    0
                };
                *fresh = false;
                carry.extend_from_slice(&buffer[skip..n]);
                let whole = carry.len() / frame * frame;
                if whole == 0 {
                    continue;
                }
                let fits = pipe_room(file).is_none_or(|room| room >= whole);
                if fits && file.write_all(&carry[..whole]).is_err() {
                    *out = None; // the decoder is gone
                    carry.clear();
                    continue;
                }
                carry.drain(..whole);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

/// Start reading the FIFO now, before anything plays, so the speaker never finds it full.
pub fn prime() {
    let _ = keeper(&fifo());
}

/// Spotify's sound for one decoder: a WAV head, then whatever librespot writes.
pub struct Stream {
    /// Taken first when dropped: a write the keeper is blocked in then fails at once.
    read: Option<OwnedFd>,
    keeper: &'static Keeper,
    id: u64,
}

impl Stream {
    pub fn start() -> io::Result<Self> {
        Self::start_at(fifo())
    }

    pub fn start_at(path: PathBuf) -> io::Result<Self> {
        let keeper = keeper(&path)?;
        let mut fds = [0; 2];
        // SAFETY: `fds` has room for the two descriptors pipe2 writes.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both descriptors were just created and are owned here alone.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        // About three seconds of 32-bit sound, so a slow moment in the decoder loses nothing.
        // SAFETY: F_SETPIPE_SZ on a pipe this function owns; failure keeps the default size.
        unsafe { libc::fcntl(write.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20) };
        let mut write = File::from(write);
        let bits = bits();
        write.write_all(&wav_header(RATE, 2, bits))?;
        let id = keeper.next.fetch_add(1, Ordering::Relaxed);
        let frame = 2 * usize::from(bits / 8);
        *keeper.out.lock().unwrap_or_else(|e| e.into_inner()) = Some((id, write, frame, true));
        Ok(Self {
            read: Some(read),
            keeper,
            id,
        })
    }

    pub fn reader(&self) -> BorrowedFd<'_> {
        self.read.as_ref().expect("open until dropped").as_fd()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        drop(self.read.take());
        let mut out = self.keeper.out.lock().unwrap_or_else(|e| e.into_inner());
        if out.as_ref().is_some_and(|(id, ..)| *id == self.id) {
            *out = None;
        }
    }
}
