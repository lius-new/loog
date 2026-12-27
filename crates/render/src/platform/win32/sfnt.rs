//! The few font tables read directly: which glyph a character is (`cmap`) and
//! the flat colour layers of an emoji (`COLR` and `CPAL`). Every read is
//! bounds checked; a damaged table just yields nothing.

fn u16_at(t: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(t.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(t: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(t.get(at..at + 4)?.try_into().ok()?))
}

/// The glyph of `code`, from a format 12 or format 4 Unicode subtable.
pub fn glyph_index(cmap: &[u8], code: u32) -> Option<u16> {
    let count = u16_at(cmap, 2)? as usize;
    let mut short = None;
    for i in 0..count {
        let record = 4 + i * 8;
        let platform = u16_at(cmap, record)?;
        let at = u32_at(cmap, record + 4)? as usize;
        // Unicode, or Windows with a Unicode encoding.
        let encoding = u16_at(cmap, record + 2)?;
        if !(platform == 0 || platform == 3 && (encoding == 1 || encoding == 10)) {
            continue;
        }
        match u16_at(cmap, at)? {
            12 => return format_12(&cmap[at..], code),
            4 => short = Some(at),
            _ => {}
        }
    }
    format_4(&cmap[short?..], u16::try_from(code).ok()?)
}

fn format_12(t: &[u8], code: u32) -> Option<u16> {
    let groups = u32_at(t, 12)? as usize;
    let (mut low, mut high) = (0, groups);
    while low < high {
        let middle = (low + high) / 2;
        let at = 16 + middle * 12;
        let (first, last) = (u32_at(t, at)?, u32_at(t, at + 4)?);
        if code < first {
            high = middle;
        } else if code > last {
            low = middle + 1;
        } else {
            let glyph = u32_at(t, at + 8)?.checked_add(code - first)?;
            return u16::try_from(glyph).ok().filter(|&g| g != 0);
        }
    }
    None
}

fn format_4(t: &[u8], code: u16) -> Option<u16> {
    let twice = u16_at(t, 6)? as usize;
    for i in 0..twice / 2 {
        if u16_at(t, 14 + i * 2)? < code {
            continue;
        }
        let first = u16_at(t, 16 + twice + i * 2)?;
        if code < first {
            return None;
        }
        let delta = u16_at(t, 16 + twice * 2 + i * 2)?;
        let range_at = 16 + twice * 3 + i * 2;
        let range = u16_at(t, range_at)? as usize;
        let glyph = if range == 0 {
            code.wrapping_add(delta)
        } else {
            match u16_at(t, range_at + range + usize::from(code - first) * 2)? {
                0 => 0,
                g => g.wrapping_add(delta),
            }
        };
        return (glyph != 0).then_some(glyph);
    }
    None
}

/// (glyph, palette entry) from the bottom layer up, for a colour glyph.
pub fn color_layers(colr: &[u8], glyph: u16) -> Option<Vec<(u16, u16)>> {
    let bases = u16_at(colr, 2)? as usize;
    let base_at = u32_at(colr, 4)? as usize;
    let layer_at = u32_at(colr, 8)? as usize;
    let (mut low, mut high) = (0, bases);
    while low < high {
        let middle = (low + high) / 2;
        let at = base_at + middle * 6;
        let found = u16_at(colr, at)?;
        if found < glyph {
            low = middle + 1;
        } else if found > glyph {
            high = middle;
        } else {
            let first = u16_at(colr, at + 2)? as usize;
            let count = u16_at(colr, at + 4)? as usize;
            return (first..first + count)
                .map(|i| Some((u16_at(colr, layer_at + i * 4)?, u16_at(colr, layer_at + i * 4 + 2)?)))
                .collect();
        }
    }
    None
}

/// RGBA of an entry of the first palette.
pub fn palette_color(cpal: &[u8], entry: u16) -> Option<[u8; 4]> {
    let records = u32_at(cpal, 8)? as usize;
    let first = u16_at(cpal, 12)? as usize;
    let at = records + (first + usize::from(entry)) * 4;
    let c = cpal.get(at..at + 4)?;
    Some([c[2], c[1], c[0], c[3]])
}

/// Whether a `gasp` table asks for smoothing across and down at `px` to the
/// em; `None` if it has no range reaching that far.
pub fn smooths_both_ways(gasp: &[u8], px: u16) -> Option<bool> {
    let read = |at: usize| Some(u16::from_be_bytes([*gasp.get(at)?, *gasp.get(at + 1)?]));
    (0..usize::from(read(2)?)).find_map(|i| {
        let (largest, behaviour) = (read(4 + i * 4)?, read(6 + i * 4)?);
        (px <= largest).then_some(behaviour & 8 != 0)
    })
}

