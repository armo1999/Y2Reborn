//! librespot's sound for the decoder. librespot (`--backend pipe`) writes 44.1 kHz 16-bit stereo
//! PCM into a FIFO; a worker reads it and writes a WAV stream into a pipe the decoder reads, as
//! FM's `arecord` does. librespot closes the FIFO between songs or when paused; the worker then
//! waits for it to open again, so one stream lasts as long as Spotify plays here.
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const FIFO: &str = "/run/reborn/spotify.pcm";
pub const RATE: u32 = 44_100;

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

pub struct Stream {
    read: OwnedFd,
    stop: Arc<AtomicBool>,
}

impl Stream {
    pub fn start() -> io::Result<Self> {
        Self::start_at(fifo())
    }

    pub fn start_at(path: PathBuf) -> io::Result<Self> {
        ensure_fifo(&path)?;
        let mut fds = [0; 2];
        // SAFETY: `fds` has room for the two descriptors pipe2 writes.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both descriptors were just created and are owned here alone.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let stop = Arc::new(AtomicBool::new(false));
        let running = stop.clone();
        std::thread::Builder::new()
            .name("spotify-pcm".into())
            .spawn(move || pump(&path, File::from(write), &running))?;
        Ok(Self { read, stop })
    }

    pub fn reader(&self) -> BorrowedFd<'_> {
        self.read.as_fd()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Copy the FIFO into the decoder's pipe until the stream is dropped or the decoder goes.
///
/// The FIFO is held open for reading and writing: it then always has a writer (this end), so a
/// read never sees end-of-file between librespot's songs, and librespot never finds it without a
/// reader (which would fail its write). librespot writes whole frames.
fn pump(path: &Path, mut out: File, stop: &AtomicBool) {
    if out.write_all(&wav_header(RATE, 2, 16)).is_err() {
        return;
    }
    let fifo = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path);
    let Ok(mut fifo) = fifo else {
        return;
    };
    let mut buffer = vec![0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        match fifo.read(&mut buffer) {
            Ok(0) => std::thread::sleep(Duration::from_millis(10)),
            Ok(n) => {
                if out.write_all(&buffer[..n]).is_err() {
                    return; // the decoder is gone
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}
