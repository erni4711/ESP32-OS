//! Incremental aspect-fit conversion from ARGB8888 rows to RGB565.

pub const MAX_OUTPUT_ROW_BYTES: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Invalid,
    Output(E),
}

pub struct Scaler {
    source_width: u32,
    source_height: u32,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    next_source: u32,
    next_output: u32,
    background: [u8; 3],
    failed: bool,
}

impl Scaler {
    pub fn new(source: (u32, u32), viewport: (u32, u32), background: [u8; 3]) -> Option<Self> {
        let (sw, sh) = source;
        let (vw, vh) = viewport;
        if sw == 0 || sh == 0 || vw == 0 || vh == 0 { return None; }
        let (width, height) = if u64::from(vw) * u64::from(sh) <= u64::from(vh) * u64::from(sw) {
            (vw, (u64::from(sh) * u64::from(vw) / u64::from(sw)).max(1) as u32)
        } else {
            ((u64::from(sw) * u64::from(vh) / u64::from(sh)).max(1) as u32, vh)
        };
        if u64::from(width) * 2 > MAX_OUTPUT_ROW_BYTES as u64 { return None; }
        Some(Self {
            source_width: sw, source_height: sh, width, height,
            x: (vw - width) / 2, y: (vh - height) / 2,
            next_source: 0, next_output: 0, background, failed: false,
        })
    }

    pub fn geometry(&self) -> (u32, u32, u32, u32) {
        (self.x, self.y, self.width, self.height)
    }

    /// Input rows must arrive exactly once in order. The callback must consume
    /// the row synchronously; its bytes are reused on the next callback.
    pub fn row<E>(
        &mut self, source_y: u32, pixels: &[u32], output: &mut [u8],
        mut emit: impl FnMut(u32, &[u8]) -> Result<(), E>,
    ) -> Result<(), Error<E>> {
        if self.failed || source_y != self.next_source || source_y >= self.source_height
            || pixels.len() != self.source_width as usize
        {
            return Err(Error::Invalid);
        }
        let length = self.width as usize * 2;
        if output.len() < length { return Err(Error::Invalid); }
        let output = &mut output[..length];
        let mapped_y = u64::from(self.next_output) * u64::from(self.source_height) / u64::from(self.height);
        if self.next_output < self.height && mapped_y == u64::from(source_y) {
            for x in 0..self.width {
                let source_x = (u64::from(x) * u64::from(self.source_width) / u64::from(self.width)) as usize;
                let argb = pixels[source_x];
                let alpha = (argb >> 24) & 0xff;
                let blend = |component: u32, background: u8| {
                    (component * alpha + u32::from(background) * (255 - alpha) + 127) / 255
                };
                let red = blend((argb >> 16) & 0xff, self.background[0]);
                let green = blend((argb >> 8) & 0xff, self.background[1]);
                let blue = blend(argb & 0xff, self.background[2]);
                let value = ((red >> 3) << 11 | (green >> 2) << 5 | blue >> 3) as u16;
                output[x as usize * 2..x as usize * 2 + 2].copy_from_slice(&value.to_le_bytes());
            }
            while self.next_output < self.height
                && u64::from(self.next_output) * u64::from(self.source_height) / u64::from(self.height) == u64::from(source_y)
            {
                if let Err(error) = emit(self.y + self.next_output, output) {
                    self.failed = true;
                    return Err(Error::Output(error));
                }
                self.next_output += 1;
            }
        }
        self.next_source += 1;
        Ok(())
    }

    pub fn complete(&self) -> bool {
        !self.failed && self.next_source == self.source_height && self.next_output == self.height
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn scales_rows_and_composites_alpha_with_bounded_output() {
        let mut scaler = Scaler::new((2, 1), (4, 4), [0, 0, 255]).unwrap();
        assert_eq!(scaler.geometry(), (0, 1, 4, 2));
        let mut row = [0; 8];
        let mut emitted = Vec::new();
        scaler.row(0, &[0xffff0000, 0x00000000], &mut row, |y, bytes| {
            emitted.push((y, bytes.to_vec()));
            Ok::<_, ()>(())
        }).unwrap();
        assert!(scaler.complete());
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[0], (1, alloc::vec![0, 0xf8, 0, 0xf8, 0x1f, 0, 0x1f, 0]));
        assert_eq!(emitted[1].0, 2);
        assert_eq!(emitted[1].1, emitted[0].1);
    }

    #[test]
    fn downscales_in_order_and_rejects_bad_rows() {
        let mut scaler = Scaler::new((1, 4), (2, 2), [0; 3]).unwrap();
        assert_eq!(scaler.geometry(), (0, 0, 1, 2));
        let mut output = [0; 2];
        assert_eq!(scaler.row(1, &[0xffffffff], &mut output, |_, _| Ok::<_, ()>(())), Err(Error::Invalid));
        let mut lines = Vec::new();
        for y in 0..4 {
            scaler.row(y, &[0xff000000 | y * 0x00550000], &mut output, |y, row| {
                lines.push((y, row.to_vec()));
                Ok::<_, ()>(())
            }).unwrap();
        }
        assert!(scaler.complete());
        assert_eq!(lines, alloc::vec![(0, alloc::vec![0, 0]), (1, alloc::vec![0, 0xa8])]);
        assert!(Scaler::new((0, 1), (1, 1), [0; 3]).is_none());
        assert!(Scaler::new((1, 1), (32769, 32769), [0; 3]).is_none());
    }

    #[test]
    fn output_failure_invalidates_the_partial_frame() {
        let mut scaler = Scaler::new((1, 1), (2, 2), [0; 3]).unwrap();
        let mut row = [0; 4];
        assert_eq!(scaler.row(0, &[0xffffffff], &mut row, |_, _| Err(7)), Err(Error::Output(7)));
        assert!(!scaler.complete());
        assert_eq!(scaler.row(0, &[0xffffffff], &mut row, |_, _| Ok::<_, i32>(())), Err(Error::Invalid));
    }
}
