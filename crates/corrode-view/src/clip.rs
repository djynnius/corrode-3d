//! Frames of a film used as a reference, read through an external
//! `ffmpeg`. Where there is none (a phone, a browser) there are no frames,
//! and a shot's still references are shown instead.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use corrode_core::frame::Frame;

/// Frames are made no wider than this.
const WIDEST: u32 = 960;
/// How far ahead to read on rather than start again further along.
const AHEAD: u64 = 48;
/// Frames kept for stepping back.
const KEPT: usize = 48;
/// How long to wait for a frame before giving the film up.
const PATIENCE: Duration = Duration::from_secs(10);

/// Whether a file's name is that of a film.
pub fn is_film(name: &str) -> bool {
    let end = Path::new(name)
        .extension()
        .and_then(|end| end.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    [
        "mp4", "mov", "m4v", "mkv", "webm", "avi", "mxf", "mpg", "mpeg", "ogv",
    ]
    .contains(&end.as_str())
}

/// An `ffmpeg` at work, handing frames over as it makes them.
struct Running {
    child: Child,
    frames: Receiver<Frame>,
    /// The number of the next frame it will hand over.
    next: u64,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A film being read at a project's frame rate.
pub struct Clip {
    file: PathBuf,
    /// Frames, and the seconds they take.
    rate: (u32, u32),
    running: Option<Running>,
    recent: VecDeque<(u64, Arc<Frame>)>,
    /// The last frame, once reached, and a number it is at or before.
    end: Option<(u64, Arc<Frame>)>,
}

/// Read one picture of a stream of PPM pictures. `None` at its end.
fn next_picture(from: &mut impl BufRead) -> Option<Frame> {
    let mut words = Vec::new();
    while words.len() < 4 {
        let mut line = String::new();
        if from.take(100).read_line(&mut line).ok()? == 0 {
            return None;
        }
        words.extend(line.split_ascii_whitespace().map(str::to_owned));
    }
    let width: u32 = words[1].parse().ok()?;
    let height: u32 = words[2].parse().ok()?;
    if words[0] != "P6" || words[3] != "255" || !(1..=8192).contains(&width.max(height)) {
        return None;
    }
    let mut rgb = vec![0; width as usize * height as usize * 3];
    from.read_exact(&mut rgb).ok()?;
    let mut frame = Frame::filled(width, height, [0, 0, 0]);
    for (to, from) in frame
        .rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rgb.as_chunks::<3>().0)
    {
        to[..3].copy_from_slice(from);
    }
    Some(frame)
}

impl Clip {
    pub fn new(file: PathBuf, rate: (u32, u32)) -> Self {
        Self {
            file,
            rate,
            running: None,
            recent: VecDeque::new(),
            end: None,
        }
    }

    /// Start reading from a place: `-ss` and a time, or `-sseof` and one.
    fn start(&self, place: [&str; 2], next: u64) -> Option<Running> {
        let mut child = Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-protocol_whitelist", "file"])
            .args(place)
            .arg("-i")
            .arg(&self.file)
            .args(["-an", "-sn", "-vf"])
            .arg(format!(
                "fps={}/{},scale='min({WIDEST},iw)':-2",
                self.rate.0, self.rate.1
            ))
            .args(["-f", "image2pipe", "-c:v", "ppm", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = BufReader::new(child.stdout.take()?);
        let (give, frames) = sync_channel(4);
        std::thread::Builder::new()
            .spawn(move || {
                while let Some(frame) = next_picture(&mut out) {
                    if give.send(frame).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Running {
            child,
            frames,
            next,
        })
    }

    /// The frame of a number, or the last one if the film is shorter.
    /// `None` if the film cannot be read.
    pub fn frame(&mut self, number: u64) -> Option<(u64, Arc<Frame>)> {
        if let Some((from, last)) = &self.end
            && number >= *from
        {
            return Some((*from, last.clone()));
        }
        if let Some((_, frame)) = self.recent.iter().find(|(kept, _)| *kept == number) {
            return Some((number, frame.clone()));
        }
        let goes_on = self
            .running
            .as_ref()
            .is_some_and(|running| number >= running.next && number - running.next <= AHEAD);
        if !goes_on {
            self.recent.clear();
            let seconds = number as f64 * f64::from(self.rate.1) / f64::from(self.rate.0);
            self.running = self.start(["-ss", &format!("{seconds:.6}")], number);
        }
        while let Some(running) = &mut self.running {
            let Ok(frame) = running.frames.recv_timeout(PATIENCE) else {
                self.running = None;
                break;
            };
            let frame = Arc::new(frame);
            let at = running.next;
            running.next += 1;
            if self.recent.len() == KEPT {
                self.recent.pop_front();
            }
            self.recent.push_back((at, frame.clone()));
            if at == number {
                return Some((number, frame));
            }
        }
        // The film ended before this frame. Hold its last one.
        let last = match self.recent.back() {
            Some((at, frame)) => (*at, frame.clone()),
            None => {
                let running = self.start(["-sseof", "-1"], 0)?;
                let mut last = None;
                while let Ok(frame) = running.frames.recv_timeout(PATIENCE) {
                    last = Some(frame);
                }
                (number, Arc::new(last?))
            }
        };
        self.end = Some(last.clone());
        Some(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_stream_of_pictures_and_stops_at_anything_else() {
        let mut stream: &[u8] =
            b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06P6\n1 1\n255\nabcP5 1 1 255\n";
        let first = next_picture(&mut stream).unwrap();
        assert_eq!((first.width, first.height), (2, 1));
        assert_eq!(first.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(
            next_picture(&mut stream).unwrap().pixel(0, 0),
            [97, 98, 99, 255]
        );
        assert!(next_picture(&mut stream).is_none());
        assert!(next_picture(&mut &b"P6\n999999 9\n255\n"[..]).is_none());
    }

    #[test]
    fn knows_films_by_their_names() {
        assert!(is_film("refs/Clip.MP4") && is_film("a.mov"));
        assert!(!is_film("a.png") && !is_film("mp4"));
    }
}
