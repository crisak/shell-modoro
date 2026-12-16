use std::io::{self, Write};
use std::time::Duration;

use crate::desktop::{
    DesktopEnv,
    notify::{Notifier, SoundPlayer},
};

pub fn desktop(title: &str) -> io::Result<()> {
    let env = DesktopEnv::from_process()
        .ok_or_else(|| io::Error::other("Desktop environment unavailable."))?;
    let sender = Notifier::detect(&env).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "No notification sender is installed.",
        )
    })?;
    sender
        .send(title, "", Duration::from_secs(3))
        .map_err(io::Error::other)
}

pub fn sound() -> io::Result<()> {
    let mut file = tempfile::Builder::new().suffix(".wav").tempfile()?;
    file.write_all(&chime())?;
    let env = DesktopEnv::from_process()
        .ok_or_else(|| io::Error::other("Desktop environment unavailable."))?;
    let player = SoundPlayer::detect(&env).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "No supported audio player is installed.",
        )
    })?;
    player
        .play(&file.path().canonicalize()?, Duration::from_secs(3))
        .map_err(io::Error::other)
}

fn chime() -> Vec<u8> {
    const RATE: u32 = 22_050;
    const SAMPLES: u32 = RATE / 4;
    let data_len = SAMPLES * 2;
    let mut wav = Vec::with_capacity((44 + data_len) as usize);
    wav.extend(b"RIFF");
    wav.extend((36 + data_len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data_len.to_le_bytes());
    for sample in 0..SAMPLES {
        let elapsed = f64::from(sample) / f64::from(RATE);
        let envelope = (elapsed * 100.0).min(1.0) * (1.0 - elapsed * 4.0);
        let wave = (elapsed * 660.0 * std::f64::consts::TAU).sin();
        wav.extend(((wave * envelope * 6000.0) as i16).to_le_bytes());
    }
    wav
}
