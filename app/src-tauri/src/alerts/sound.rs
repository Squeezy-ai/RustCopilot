//! Non-blocking alert beep played through rodio on a background thread.

use std::f32::consts::TAU;

/// Plays a short 880 Hz beep without blocking the caller.
///
/// All audio work happens on a dedicated thread; errors are logged, never
/// propagated, so a missing/failed audio device never breaks alerting.
pub fn beep() {
    std::thread::spawn(|| {
        if let Err(e) = play_beep() {
            tracing::warn!("failed to play alert beep: {e:#}");
        }
    });
}

/// Generates and plays the beep; runs on the background thread.
fn play_beep() -> anyhow::Result<()> {
    const SAMPLE_RATE: u32 = 44100;
    const DURATION_SECS: f32 = 0.25;
    const FREQ_HZ: f32 = 880.0;

    let total = (SAMPLE_RATE as f32 * DURATION_SECS) as usize;
    let fade_len = (total / 5).max(1); // fade out over the last ~20% to avoid clicks

    let mut samples: Vec<i16> = Vec::with_capacity(total);
    for i in 0..total {
        let t = i as f32 / SAMPLE_RATE as f32;
        let mut value = (TAU * FREQ_HZ * t).sin();
        if i > total - fade_len {
            value *= (total - i) as f32 / fade_len as f32;
        }
        samples.push((value * i16::MAX as f32) as i16);
    }

    // rodio 0.23 replaced OutputStream/Sink with DeviceSinkBuilder/Player, and
    // SamplesBuffer now stores f32 samples (rodio::Sample == f32), so the i16
    // buffer generated above is converted to f32 in [-1.0, 1.0] for playback.
    let samples_f32: Vec<f32> = samples.iter().map(|&s| s as f32 / 32768.0).collect();

    let device_sink = rodio::DeviceSinkBuilder::open_default_sink()
        .map_err(|e| anyhow::anyhow!("failed to open default audio sink: {e}"))?;
    let player = rodio::Player::connect_new(device_sink.mixer());
    let channels = std::num::NonZeroU16::new(1).expect("channel count is nonzero");
    let sample_rate = std::num::NonZeroU32::new(SAMPLE_RATE).expect("sample rate is nonzero");
    let source = rodio::buffer::SamplesBuffer::new(channels, sample_rate, samples_f32);

    player.append(source);
    // Blocks this background thread (not the caller) until the beep finishes.
    player.sleep_until_end();
    Ok(())
}
