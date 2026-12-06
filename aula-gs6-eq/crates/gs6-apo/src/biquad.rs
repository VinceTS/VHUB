use core::f32::consts::PI;
use gs6_shared::EQ_FREQS;

const MAX_CHANNELS: usize = 8;

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32, b1: f32, b2: f32,
    a1: f32, a2: f32,
    z1: [f32; MAX_CHANNELS],
    z2: [f32; MAX_CHANNELS],
}

impl Biquad {
    pub fn set_peaking(&mut self, sample_rate: f32, freq: f32, q: f32, gain_db: f32) {
        if gain_db.abs() < 0.01 || freq >= sample_rate * 0.49 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);

        let inv_a0 = 1.0 / (1.0 + alpha / a);
        self.b0 = (1.0 + alpha * a) * inv_a0;
        self.b1 = (-2.0 * cos_w0) * inv_a0;
        self.b2 = (1.0 - alpha * a) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha / a) * inv_a0;
    }

    #[inline(always)]
    pub fn process(&mut self, x: f32, ch: usize) -> f32 {
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y
    }

    pub fn reset(&mut self) {
        self.z1 = [0.0; MAX_CHANNELS];
        self.z2 = [0.0; MAX_CHANNELS];
    }
}

pub struct EqEngine {
    bands: [Biquad; 10],
    preamp_linear: f32,
    enabled: bool,
    last_version: u32,
    sample_rate: f32,
    channels: usize,
}

impl EqEngine {
    pub fn new() -> Self {
        let mut engine = Self {
            bands: [Biquad::default(); 10],
            preamp_linear: 1.0,
            enabled: true,
            last_version: u32::MAX,
            sample_rate: 48000.0,
            channels: 2,
        };
        engine.recalc(0.0, &[0.0; 10]);
        engine
    }

    pub fn configure(&mut self, sample_rate: f32, channels: usize) {
        self.sample_rate = sample_rate;
        self.channels = channels.min(MAX_CHANNELS).max(1);
        for b in &mut self.bands {
            b.reset();
        }
        self.last_version = u32::MAX;
    }

    pub fn sync_from_shm(&mut self, ver: u32, enabled: bool, preamp_db: f32, gains: &[f32; 10]) {
        if ver == self.last_version {
            return;
        }
        self.last_version = ver;
        self.enabled = enabled;
        self.recalc(preamp_db, gains);
    }

    fn recalc(&mut self, preamp_db: f32, gains: &[f32; 10]) {
        self.preamp_linear = 10.0_f32.powf(preamp_db.clamp(-18.0, 18.0) / 20.0);
        for (i, band) in self.bands.iter_mut().enumerate() {
            band.set_peaking(self.sample_rate, EQ_FREQS[i], 1.41, gains[i].clamp(-12.0, 12.0));
        }
    }

    /// Xử lý trực tiếp buffer PCM float 32-bit (không cấp phát bộ nhớ)
    pub fn process_buffer(&mut self, input: &[f32], output: &mut [f32]) {
        if !self.enabled {
            if !core::ptr::eq(input.as_ptr(), output.as_ptr()) {
                output.copy_from_slice(input);
            }
            return;
        }

        let ch_count = self.channels;
        for (in_frame, out_frame) in input
            .chunks_exact(ch_count)
            .zip(output.chunks_exact_mut(ch_count))
        {
            for ch in 0..ch_count {
                let mut sample = in_frame[ch] * self.preamp_linear;
                for band in &mut self.bands {
                    sample = band.process(sample, ch);
                }
                // Soft-clip nhẹ tránh méo vỡ tiếng nếu kéo bass quá cao
                out_frame[ch] = sample.clamp(-1.0, 1.0);
            }
        }
    }
}