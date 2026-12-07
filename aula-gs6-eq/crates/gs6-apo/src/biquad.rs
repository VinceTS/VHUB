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
}
    /// Xử lý trực tiếp buffer PCM float 32-bit (không cấp phát bộ nhớ)
    /// Xử lý trực tiếp trên 1 buffer PCM float 32-bit (không aliasing, không cấp phát)
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SampleFormat {
    Float32,
    Int16,
    Int24,
    Int32,
}

impl EqEngine {
    #[inline(always)]
    fn filter_sample(&mut self, x: f32, ch: usize) -> f32 {
        let mut s = x * self.preamp_linear;
        for band in &mut self.bands {
            s = band.process(s, ch);
        }
        s.clamp(-1.0, 1.0)
    }

    pub fn process_bytes(&mut self, fmt: SampleFormat, frames: usize, out_ptr: *mut u8) {
        if !self.enabled || frames == 0 {
            return;
        }
        let ch_count = self.channels;
        let total = frames * ch_count;

        unsafe {
            match fmt {
                SampleFormat::Float32 => {
                    let buf = core::slice::from_raw_parts_mut(out_ptr as *mut f32, total);
                    for frame in buf.chunks_exact_mut(ch_count) {
                        for ch in 0..ch_count {
                            frame[ch] = self.filter_sample(frame[ch], ch);
                        }
                    }
                }
                SampleFormat::Int16 => {
                    let buf = core::slice::from_raw_parts_mut(out_ptr as *mut i16, total);
                    for frame in buf.chunks_exact_mut(ch_count) {
                        for ch in 0..ch_count {
                            let y = self.filter_sample(frame[ch] as f32 / 32768.0, ch);
                            frame[ch] = (y * 32767.0) as i16;
                        }
                    }
                }
                SampleFormat::Int32 => {
                    let buf = core::slice::from_raw_parts_mut(out_ptr as *mut i32, total);
                    for frame in buf.chunks_exact_mut(ch_count) {
                        for ch in 0..ch_count {
                            let y = self.filter_sample(frame[ch] as f32 / 2_147_483_648.0, ch);
                            frame[ch] = (y * 2_147_483_647.0) as i32;
                        }
                    }
                }
                SampleFormat::Int24 => {
                    let buf = core::slice::from_raw_parts_mut(out_ptr, total * 3);
                    for f in 0..frames {
                        for ch in 0..ch_count {
                            let idx = (f * ch_count + ch) * 3;
                            let raw = ((buf[idx] as i32)
                                | ((buf[idx + 1] as i32) << 8)
                                | ((buf[idx + 2] as i32) << 16))
                                << 8
                                >> 8;
                            let y = self.filter_sample(raw as f32 / 8_388_608.0, ch);
                            let out = (y * 8_388_607.0) as i32;
                            buf[idx] = (out & 0xFF) as u8;
                            buf[idx + 1] = ((out >> 8) & 0xFF) as u8;
                            buf[idx + 2] = ((out >> 16) & 0xFF) as u8;
                        }
                    }
                }
            }
        }
    }
}