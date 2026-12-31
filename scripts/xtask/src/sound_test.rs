//! Plays sound in a virtual machine and listens to what its card has played.

use std::time::Duration;

use crate::boot_test::{Actions, READY, boot, type_text, wait_for_text};
use crate::qemu::Machine;
use crate::{First, Result, build_image, output};

/// A tone in a recording.
struct Tone {
    seconds: f64,
    height: f64,
    loudest: u16,
}

/// Finds tones in a recording of 44.1 kHz with two channels. Between two of them
/// is a moment of near silence, however short.
fn listen(file: &[u8]) -> Vec<Tone> {
    const HEAD: usize = 44;
    const RATE: f64 = 44_100.0;
    const SILENCE: usize = 30;
    let frames = file.get(HEAD..).unwrap_or(&[]).as_chunks::<4>().0.iter();
    let left: Vec<i16> = frames.map(|f| i16::from_le_bytes([f[0], f[1]])).collect();
    let mut tones = Vec::new();
    let (mut start, mut quiet) = (0, 0);
    for (at, sample) in left.iter().chain(&[0; SILENCE]).enumerate() {
        quiet = if sample.unsigned_abs() < 150 { quiet + 1 } else { 0 };
        if quiet < SILENCE {
            continue;
        }
        let part = left.get(start..at + 1 - quiet).unwrap_or(&[]);
        if part.len() > 4_410 {
            let ups = part.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
            let seconds = part.len() as f64 / RATE;
            let loudest = part.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            tones.push(Tone { seconds, height: ups as f64 / seconds, loudest });
        }
        start = at + 1;
    }
    tones
}

pub fn run() -> Result<()> {
    let disk = build_image(&["input-test"], First::Terminal)?;
    for (name, card) in [
        ("sound-ac97", "-device AC97,audiodev=a"),
        ("sound-hda", "-device intel-hda -device hda-output,audiodev=a"),
    ] {
        let recording = output()?.join(format!("{name}.wav"));
        let _ = std::fs::remove_file(&recording);
        let options = format!("-audiodev wav,id=a,path={} {card}", recording.display());
        let extra = options.split(' ').map(str::to_owned).collect();
        let machine = Machine { extra, ..Default::default() };
        let actions: Actions = &|qmp, log| {
            for (volume, height) in [(100, 440), (50, 1000)] {
                type_text(qmp, &format!("volume {volume}\n"))?;
                wait_for_text(log, &format!("screen: Volume {volume}"))?;
                // While all processors are busy.
                type_text(qmp, "primes &\n")?;
                type_text(qmp, &format!("play tone {height}\n"))?;
                std::thread::sleep(Duration::from_secs(4));
            }
            Ok(())
        };
        boot(name, &machine, &disk, READY, actions)?;
        let tones = listen(&std::fs::read(&recording)?);
        let [first, second] = &tones[..] else {
            return Err(format!("{name}: {} tones instead of 2", tones.len()).into());
        };
        for (tone, height) in [(first, 440.0), (second, 1000.0)] {
            println!(
                "        {name}: {:.1} Hz, {:.2} s, loudness {}",
                tone.height, tone.seconds, tone.loudest
            );
            // Gaps or repetitions would change both.
            if (tone.height - height).abs() > height / 100.0 || !(0.9..1.1).contains(&tone.seconds)
            {
                return Err(format!("{name}: this is no clean tone of {height} Hz").into());
            }
        }
        // Half the volume is a quarter of the height of the wave.
        let ratio = f64::from(first.loudest) / f64::from(second.loudest.max(1));
        if !(3.5..4.5).contains(&ratio) {
            return Err(format!("{name}: the volume is wrong by {ratio:.1}").into());
        }
        println!("passed: {name}");
    }
    Ok(())
}
