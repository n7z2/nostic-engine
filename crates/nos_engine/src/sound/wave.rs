//! What tools show of a sound file, for the editor's Sound tab: what its header says
//! ([`SoundHeader`]: channels, rate, length, read without unpacking it) and its wave per
//! channel at any zoom ([`SoundWave`]). Not game code: no C API. (Unreal: a Sound Wave's
//! `NumChannels`, `SampleRate` and `Duration`, and the picture of its wave in its editor.)

use std::{
    fs::File,
    io::{Cursor, Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};

use kira::{sound::static_sound::StaticSoundData, Frame};
use symphonia::core::io::{MediaSource, MediaSourceStream};

use super::says_how_long;
use crate::import::SoundDecoding;

/// What the mixer keeps of each sample of a sound unpacked whole: two channels (a mono one
/// too) of four bytes.
const BYTES_A_FRAME: u64 = 8;

/// What a sound file's header says about it, read without unpacking it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundHeader {
    /// 1 for mono, 2 for stereo: the engine plays no others.
    pub channels: u16,
    /// Its samples a second.
    pub rate: u32,
    /// How long it is in seconds, if its file says: an .mp3 only does in a first frame
    /// some programs write, and is unpacked whole to know (as the engine plays it then).
    pub length: Option<f64>,
}

impl SoundHeader {
    /// What the file at `path` says, reading only its start (and, for an .ogg, its end);
    /// none if it isn't a sound the engine reads.
    pub fn read(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let counted = says_how_long(&start_of(&mut file)?);
        file.seek(SeekFrom::Start(0)).ok()?;
        Self::probe(Box::new(file), counted)
    }

    /// What a sound file's `bytes` say.
    pub fn of_bytes(bytes: Arc<[u8]>) -> Option<Self> {
        let counted = says_how_long(&bytes);
        Self::probe(Box::new(Cursor::new(bytes)), counted)
    }

    fn probe(source: Box<dyn MediaSource>, counted: bool) -> Option<Self> {
        // As kira reads it.
        let stream = MediaSourceStream::new(source, Default::default());
        let probed = symphonia::default::get_probe().format(&Default::default(), stream, &Default::default(), &Default::default()).ok()?;
        let params = &probed.format.default_track()?.codec_params;
        let rate = params.sample_rate.filter(|rate| *rate > 0)?;
        let channels = params.channels.map(|channels| channels.count() as u16).filter(|count| (1..=2).contains(count))?;
        let length = params.n_frames.filter(|_| counted).map(|frames| frames as f64 / f64::from(rate));
        Some(Self { channels, rate, length })
    }

    /// The bytes the engine keeps of it in memory unpacked as `decoding` says, its file
    /// being `disk` bytes: all of it ready to be heard, or its file as it is while it plays
    /// (one that doesn't say how long it is is unpacked whole). None while that's unknown.
    pub fn memory(&self, decoding: SoundDecoding, disk: u64) -> Option<u64> {
        let length = self.length?;
        Some(match decoding {
            SoundDecoding::WhilePlaying => disk,
            SoundDecoding::WhenLoaded => frames_in(length, self.rate) * BYTES_A_FRAME,
        })
    }
}

fn frames_in(seconds: f64, rate: u32) -> u64 {
    (seconds * f64::from(rate)).round() as u64
}

/// The start of a sound file: its title and such, if it has any, and 4 KB after them.
fn start_of(file: &mut File) -> Option<Vec<u8>> {
    let mut start = vec![0; 10];
    let read = file.read(&mut start).ok()?;
    start.truncate(read);
    let title = match start.as_slice() {
        [b'I', b'D', b'3', _, _, _, a, b, c, d] => [a, b, c, d].iter().fold(0, |size, part| size << 7 | (**part & 0x7f) as u64) + 10,
        _ => 0,
    };
    let mut rest = Vec::new();
    file.take(title + 4096 - start.len() as u64).read_to_end(&mut rest).ok()?;
    start.extend(rest);
    Some(start)
}

/// The samples in a part at the first level of [`SoundWave`].
const PART: usize = 64;

/// A sound's wave, per channel: made once from its file (it unpacks all of it, so on
/// another thread for a long one), then drawn at any zoom with [`SoundWave::columns`].
pub struct SoundWave {
    channels: usize,
    rate: u32,
    frames: Arc<[Frame]>,
    /// By level (parts of 64 samples, then 128, 256...), by part, by channel: its lowest
    /// and highest sample.
    levels: Vec<Vec<[[f32; 2]; 2]>>,
}

impl SoundWave {
    /// The wave of a sound file's `bytes`, unpacked as the engine unpacks it; why not, if
    /// it can't be.
    pub fn read(bytes: Vec<u8>) -> Result<Self, String> {
        let bytes: Arc<[u8]> = bytes.into();
        let header = SoundHeader::of_bytes(bytes.clone()).ok_or("It isn't a sound the engine reads (.wav, .ogg, .mp3 or .flac, mono or stereo)")?;
        let sound = StaticSoundData::from_cursor(Cursor::new(bytes)).map_err(|why| why.to_string())?;
        Ok(Self::of(sound.frames, sound.sample_rate, header.channels))
    }

    /// The wave of these `frames`, `rate` a second, of which `channels` (1 or 2) are its own.
    pub fn of(frames: Arc<[Frame]>, rate: u32, channels: u16) -> Self {
        let fold = |[l, r]: [[f32; 2]; 2], frame: &Frame| [[l[0].min(frame.left), l[1].max(frame.left)], [r[0].min(frame.right), r[1].max(frame.right)]];
        let none = [[f32::MAX, f32::MIN]; 2];
        let mut levels = vec![frames.chunks(PART).map(|part| part.iter().fold(none, fold)).collect::<Vec<_>>()];
        while levels.last().is_some_and(|level| level.len() > 1) {
            let next = levels.last().unwrap().chunks(2).map(|two| two.iter().fold(none, |a, b| merge(a, *b))).collect();
            levels.push(next);
        }
        Self { channels: usize::from(channels.clamp(1, 2)), rate: rate.max(1), frames, levels }
    }

    /// 1 for mono, 2 for stereo.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Its samples a second.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Its samples, of each channel.
    pub fn frames(&self) -> usize {
        self.frames.len()
    }

    /// How long it is, in seconds, to the sample.
    pub fn length(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.rate)
    }

    /// The bytes the engine keeps of it unpacked whole.
    pub fn memory_unpacked(&self) -> u64 {
        self.frames.len() as u64 * BYTES_A_FRAME
    }

    /// The lowest and highest sample of `channel` (0 left or mono, 1 right), -1 to 1, in
    /// each of `count` equal parts of the time from `from` to `to` seconds; 0 and 0 in a
    /// part outside the sound. A part shorter than a sample has the sample it's in. Quick
    /// at any zoom: a part of many samples is read from parts made beforehand, and may
    /// take in a little of its neighbours' (less than a fourth of its own).
    pub fn columns(&self, channel: usize, from: f64, to: f64, count: usize) -> Vec<[f32; 2]> {
        let (rate, side) = (f64::from(self.rate), channel.min(self.channels - 1));
        let per = (to - from) * rate / count.max(1) as f64;
        let all = self.frames.len() as i64;
        (0..count)
            .map(|nth| {
                let start = (from * rate + nth as f64 * per).floor() as i64;
                let end = ((from * rate + (nth + 1) as f64 * per).floor() as i64).max(start + 1);
                let (start, end) = (start.clamp(0, all) as usize, end.clamp(0, all) as usize);
                if start >= end {
                    return [0.0; 2];
                }
                self.lowest_and_highest(side, start, end)
            })
            .collect()
    }

    fn lowest_and_highest(&self, side: usize, start: usize, end: usize) -> [f32; 2] {
        let length = end - start;
        if length < PART * 8 {
            let sample = |frame: &Frame| if side == 0 { frame.left } else { frame.right };
            return self.frames[start..end].iter().fold([f32::MAX, f32::MIN], |[low, high], frame| [low.min(sample(frame)), high.max(sample(frame))]);
        }
        // The level whose parts are at most an eighth of it.
        let level = ((length / (PART * 8)).ilog2() as usize).min(self.levels.len() - 1);
        let part = PART << level;
        let parts = &self.levels[level][start / part..=((end - 1) / part).min(self.levels[level].len() - 1)];
        parts.iter().fold([f32::MAX, f32::MIN], |[low, high], both| [low.min(both[side][0]), high.max(both[side][1])])
    }
}

fn merge(a: [[f32; 2]; 2], b: [[f32; 2]; 2]) -> [[f32; 2]; 2] {
    [0, 1].map(|side| [a[side][0].min(b[side][0]), a[side][1].max(b[side][1])])
}
