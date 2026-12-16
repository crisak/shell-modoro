use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub fn desktop(title: &str) -> io::Result<()> {
    run(Command::new("notify-send").args(["--app-name=Shell Modoro", "--", title]))
}

pub fn sound() -> io::Result<()> {
    let mut file = tempfile::Builder::new().suffix(".wav").tempfile()?;
    file.write_all(&chime())?;
    for player in ["pw-play", "paplay", "aplay"] {
        match run(Command::new(player).arg(file.path())) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => return result,
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "No supported audio player is installed.",
    ))
}

fn run(command: &mut Command) -> io::Result<()> {
    let label = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!("{label} exited with {status}.")))
            };
        }
        thread::sleep(Duration::from_millis(30));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        format!("{label} timed out."),
    ))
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
