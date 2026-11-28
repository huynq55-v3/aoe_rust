/// Standard AoE1 / Rise of Rome player color ramp base indices in Palette 50500.
/// Order: Blue, Red, Yellow, Brown, Orange, Green, Grey, Cyan.
pub const PLAYER_COLOR_BASES: [u8; 8] = [16, 32, 48, 64, 80, 96, 112, 128];

#[derive(Debug, Clone)]
pub struct Palette {
    pub colors: [[u8; 4]; 256],
}

impl Default for Palette {
    fn default() -> Self {
        let mut colors = [[0u8; 4]; 256];
        for (i, c) in colors.iter_mut().enumerate() {
            let v = i as u8;
            *c = [v, v, v, 255];
        }
        Self { colors }
    }
}

impl Palette {
    /// Parses an ASCII `JASC-PAL` palette (256 RGB entries) into RGBA8 colors.
    pub fn from_jasc_pal(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes)
            .map_err(|e| format!("Invalid UTF-8/ASCII in JASC-PAL: {e}"))?;
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());

        let magic = lines.next().ok_or("Empty JASC-PAL")?;
        if magic != "JASC-PAL" {
            return Err(format!("Unexpected JASC-PAL header: {magic:?}"));
        }
        let version = lines.next().ok_or("Missing JASC-PAL version")?;
        if version != "0100" {
            return Err(format!("Unexpected JASC-PAL version: {version:?}"));
        }
        let count_str = lines.next().ok_or("Missing JASC-PAL color count")?;
        let count: usize = count_str
            .parse()
            .map_err(|_| format!("Invalid JASC-PAL count: {count_str:?}"))?;
        if count != 256 {
            return Err(format!("Expected 256 palette colors, got {count}"));
        }

        let mut colors = [[0u8; 4]; 256];
        for (idx, color) in colors.iter_mut().enumerate() {
            let line = lines
                .next()
                .ok_or_else(|| format!("JASC-PAL ended early at index {idx}"))?;
            let mut parts = line.split_whitespace();
            let r: u8 = parts
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("Invalid R channel at index {idx}: {line:?}"))?;
            let g: u8 = parts
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("Invalid G channel at index {idx}: {line:?}"))?;
            let b: u8 = parts
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("Invalid B channel at index {idx}: {line:?}"))?;
            *color = [r, g, b, 255];
        }

        Ok(Self { colors })
    }

    /// Returns the base palette index for a player color slot (`0..8`).
    pub fn player_base(player_color_idx: u8) -> u8 {
        PLAYER_COLOR_BASES[(player_color_idx as usize) % PLAYER_COLOR_BASES.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_jasc_pal() {
        let mut s = String::from("JASC-PAL\r\n0100\r\n256\r\n");
        for i in 0..256 {
            s.push_str(&format!("{i} {} {}\r\n", (i * 2) % 256, 255 - i));
        }
        let pal = Palette::from_jasc_pal(s.as_bytes()).expect("valid palette");
        assert_eq!(pal.colors[0], [0, 0, 255, 255]);
        assert_eq!(pal.colors[16], [16, 32, 239, 255]);
        assert_eq!(pal.colors[255], [255, 254, 0, 255]);
    }
}
