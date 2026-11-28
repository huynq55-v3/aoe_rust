use crate::palette::Palette;

#[derive(Debug, Clone, Copy)]
pub struct SlpFrameInfo {
    pub cmd_table_offset: u32,
    pub outline_table_offset: u32,
    pub palette_offset: u32,
    pub properties: u32,
    pub width: i32,
    pub height: i32,
    pub hotspot_x: i32,
    pub hotspot_y: i32,
}

#[derive(Debug, Clone)]
pub struct DecodedSprite {
    pub width: u32,
    pub height: u32,
    pub hotspot_x: i32,
    pub hotspot_y: i32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct SlpFile<'a> {
    data: &'a [u8],
    pub version: [u8; 4],
    pub num_frames: u32,
    pub frames: Vec<SlpFrameInfo>,
}

impl<'a> SlpFile<'a> {
    /// Parses an SLP `2.0N` sprite sheet header and frame directory from raw bytes.
    pub fn parse(data: &'a [u8]) -> Result<Self, String> {
        if data.len() < 32 {
            return Err("SLP shorter than 32-byte header".to_string());
        }
        let version: [u8; 4] = data[0..4].try_into().unwrap();
        let num_frames = u32::from_le_bytes(data[4..8].try_into().unwrap());
        let dir_end = 32usize
            .checked_add(num_frames as usize * 32)
            .ok_or("SLP frame count overflow")?;
        if data.len() < dir_end {
            return Err("SLP truncated in frame directory".to_string());
        }

        let mut frames = Vec::with_capacity(num_frames as usize);
        for i in 0..num_frames as usize {
            let off = 32 + i * 32;
            frames.push(SlpFrameInfo {
                cmd_table_offset: read_u32(data, off),
                outline_table_offset: read_u32(data, off + 4),
                palette_offset: read_u32(data, off + 8),
                properties: read_u32(data, off + 12),
                width: read_i32(data, off + 16),
                height: read_i32(data, off + 20),
                hotspot_x: read_i32(data, off + 24),
                hotspot_y: read_i32(data, off + 28),
            });
        }

        Ok(Self {
            data,
            version,
            num_frames,
            frames,
        })
    }

    /// Returns frame indices corresponding to flat diamond terrain tiles (`width >= 64 && height == 33`),
    /// filtering out sloped `65x17` tiles present in water/elevation terrain SLPs.
    pub fn flat_frame_indices(&self) -> Vec<usize> {
        self.frames
            .iter()
            .enumerate()
            .filter_map(|(idx, f)| {
                if f.width >= 64 && f.height == 33 {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Decodes a single SLP frame to RGBA8 pixels using `palette` and `player_color_base`.
    pub fn decode_frame(
        &self,
        frame_idx: usize,
        palette: &Palette,
        player_color_base: u8,
        flip_x: bool,
    ) -> Option<DecodedSprite> {
        let info = self.frames.get(frame_idx)?;
        if info.width <= 0 || info.height <= 0 || info.width > 2048 || info.height > 2048 {
            return None;
        }
        let w = info.width as usize;
        let h = info.height as usize;
        let outline_base = info.outline_table_offset as usize;
        let cmd_base = info.cmd_table_offset as usize;
        if outline_base.checked_add(h * 4)? > self.data.len()
            || cmd_base.checked_add(h * 4)? > self.data.len()
        {
            return None;
        }

        let mut rgba = vec![0u8; w * h * 4];
        let data = self.data;

        for y in 0..h {
            let out_off = outline_base + y * 4;
            let left = u16::from_le_bytes([data[out_off], data[out_off + 1]]);
            let right = u16::from_le_bytes([data[out_off + 2], data[out_off + 3]]);
            if left == 0x8000 || right == 0x8000 {
                continue;
            }

            let mut pos = read_u32(data, cmd_base + y * 4) as usize;
            let mut x = left as usize;
            let row_start = y * w * 4;

            while pos < data.len() {
                let cmd = data[pos];
                pos += 1;
                if cmd == 0x0F {
                    break;
                }

                let low2 = cmd & 0x03;
                let low4 = cmd & 0x0F;

                if low2 == 0x00 {
                    let n = (cmd >> 2) as usize;
                    for _ in 0..n {
                        if pos >= data.len() {
                            break;
                        }
                        let c = data[pos] as usize;
                        pos += 1;
                        emit_pixel(&mut rgba, row_start, w, x, palette.colors[c]);
                        x += 1;
                    }
                } else if low2 == 0x01 {
                    let mut n = (cmd >> 2) as usize;
                    if n == 0 {
                        if pos >= data.len() {
                            break;
                        }
                        n = data[pos] as usize;
                        pos += 1;
                    }
                    x += n;
                } else if low4 == 0x02 {
                    if pos >= data.len() {
                        break;
                    }
                    let n = (((cmd & 0xF0) as usize) << 4) | data[pos] as usize;
                    pos += 1;
                    for _ in 0..n {
                        if pos >= data.len() {
                            break;
                        }
                        let c = data[pos] as usize;
                        pos += 1;
                        emit_pixel(&mut rgba, row_start, w, x, palette.colors[c]);
                        x += 1;
                    }
                } else if low4 == 0x03 {
                    if pos >= data.len() {
                        break;
                    }
                    let n = (((cmd & 0xF0) as usize) << 4) | data[pos] as usize;
                    pos += 1;
                    x += n;
                } else if low4 == 0x06 {
                    let mut n = (cmd >> 4) as usize;
                    if n == 0 {
                        if pos >= data.len() {
                            break;
                        }
                        n = data[pos] as usize;
                        pos += 1;
                    }
                    for _ in 0..n {
                        if pos >= data.len() {
                            break;
                        }
                        let offset = data[pos];
                        pos += 1;
                        let c = player_color_base.wrapping_add(offset) as usize;
                        emit_pixel(&mut rgba, row_start, w, x, palette.colors[c]);
                        x += 1;
                    }
                } else if low4 == 0x07 {
                    let mut n = (cmd >> 4) as usize;
                    if n == 0 {
                        if pos >= data.len() {
                            break;
                        }
                        n = data[pos] as usize;
                        pos += 1;
                    }
                    if pos >= data.len() {
                        break;
                    }
                    let c = data[pos] as usize;
                    pos += 1;
                    let col = palette.colors[c];
                    for _ in 0..n {
                        emit_pixel(&mut rgba, row_start, w, x, col);
                        x += 1;
                    }
                } else if low4 == 0x0A {
                    let mut n = (cmd >> 4) as usize;
                    if n == 0 {
                        if pos >= data.len() {
                            break;
                        }
                        n = data[pos] as usize;
                        pos += 1;
                    }
                    if pos >= data.len() {
                        break;
                    }
                    let offset = data[pos];
                    pos += 1;
                    let c = player_color_base.wrapping_add(offset) as usize;
                    let col = palette.colors[c];
                    for _ in 0..n {
                        emit_pixel(&mut rgba, row_start, w, x, col);
                        x += 1;
                    }
                } else if low4 == 0x0B {
                    let mut n = (cmd >> 4) as usize;
                    if n == 0 {
                        if pos >= data.len() {
                            break;
                        }
                        n = data[pos] as usize;
                        pos += 1;
                    }
                    for _ in 0..n {
                        emit_pixel(&mut rgba, row_start, w, x, [0, 0, 0, 110]);
                        x += 1;
                    }
                } else if low4 == 0x0E {
                    match cmd {
                        0x4E | 0x6E => x += 1,
                        0x5E | 0x7E => {
                            if pos >= data.len() {
                                break;
                            }
                            let n = data[pos] as usize;
                            pos += 1;
                            x += n;
                        }
                        _ => {}
                    }
                } else {
                    break;
                }
            }
        }

        let mut hotspot_x = info.hotspot_x;
        if flip_x {
            for y in 0..h {
                let row = &mut rgba[y * w * 4..(y + 1) * w * 4];
                for lx in 0..(w / 2) {
                    let rx = w - 1 - lx;
                    for ch in 0..4 {
                        row.swap(lx * 4 + ch, rx * 4 + ch);
                    }
                }
            }
            hotspot_x = info.width - 1 - hotspot_x;
        }

        Some(DecodedSprite {
            width: w as u32,
            height: h as u32,
            hotspot_x,
            hotspot_y: info.hotspot_y,
            rgba,
        })
    }
}

#[inline]
fn emit_pixel(rgba: &mut [u8], row_start: usize, width: usize, x: usize, color: [u8; 4]) {
    if x < width {
        let p = row_start + x * 4;
        rgba[p..p + 4].copy_from_slice(&color);
    }
}

#[inline]
fn read_u32(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_i32(data: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_slp() -> Vec<u8> {
        // 1 frame, 4x2 pixels, hotspot (1, 1)
        let mut buf = vec![0u8; 32 + 32];
        buf[0..4].copy_from_slice(b"2.0N");
        buf[4..8].copy_from_slice(&1u32.to_le_bytes());

        let outline_off = 64u32;
        let cmd_off = 72u32;
        let row0_cmd = 80u32;

        // Frame 0 header at 32..64
        buf[32..36].copy_from_slice(&cmd_off.to_le_bytes());
        buf[36..40].copy_from_slice(&outline_off.to_le_bytes());
        buf[48..52].copy_from_slice(&4i32.to_le_bytes()); // width
        buf[52..56].copy_from_slice(&2i32.to_le_bytes()); // height
        buf[56..60].copy_from_slice(&1i32.to_le_bytes()); // hx
        buf[60..64].copy_from_slice(&1i32.to_le_bytes()); // hy

        // Outlines: row 0 left=0 right=0, row 1 left=1 right=0
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());

        // Cmd offsets placeholders (row0, row1)
        buf.extend_from_slice(&row0_cmd.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // patched below

        // Row 0: lesser copy 2 pixels (idx 1, 2), skip 1 (0x05), player color fill 1 (0x1A, off 3), EOL
        buf.push(2 << 2); // 0x08
        buf.push(1);
        buf.push(2);
        buf.push(1 << 2 | 0x01); // skip 1
        buf.push(1 << 4 | 0x0A); // player color fill 1
        buf.push(3);
        buf.push(0x0F);

        let row1_cmd = buf.len() as u32;
        buf[76..80].copy_from_slice(&row1_cmd.to_le_bytes());
        // Row 1 (starts at x=1): fill 2 (0x27, color 5), shadow 1 (0x1B), EOL
        buf.push(2 << 4 | 0x07);
        buf.push(5);
        buf.push(1 << 4 | 0x0B);
        buf.push(0x0F);

        buf
    }

    #[test]
    fn decodes_slp_opcodes_and_flip_x() {
        let mut pal = Palette::default();
        pal.colors[1] = [10, 20, 30, 255];
        pal.colors[2] = [40, 50, 60, 255];
        pal.colors[5] = [200, 100, 50, 255];
        pal.colors[19] = [0, 0, 255, 255]; // base 16 + 3

        let raw = build_test_slp();
        let slp = SlpFile::parse(&raw).expect("valid slp");
        let sp = slp.decode_frame(0, &pal, 16, false).expect("decode");
        assert_eq!((sp.width, sp.height, sp.hotspot_x, sp.hotspot_y), (4, 2, 1, 1));
        assert_eq!(&sp.rgba[0..4], &[10, 20, 30, 255]);
        assert_eq!(&sp.rgba[4..8], &[40, 50, 60, 255]);
        assert_eq!(&sp.rgba[8..12], &[0, 0, 0, 0]);
        assert_eq!(&sp.rgba[12..16], &[0, 0, 255, 255]);
        // Row 1
        assert_eq!(&sp.rgba[16..20], &[0, 0, 0, 0]);
        assert_eq!(&sp.rgba[20..24], &[200, 100, 50, 255]);
        assert_eq!(&sp.rgba[24..28], &[200, 100, 50, 255]);
        assert_eq!(&sp.rgba[28..32], &[0, 0, 0, 110]);

        let sp_flip = slp.decode_frame(0, &pal, 16, true).expect("decode flipped");
        assert_eq!(sp_flip.hotspot_x, 2);
        assert_eq!(&sp_flip.rgba[0..4], &[0, 0, 255, 255]);
        assert_eq!(&sp_flip.rgba[12..16], &[10, 20, 30, 255]);
    }
}
