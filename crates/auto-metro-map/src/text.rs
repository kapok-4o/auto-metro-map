//! Station name measurements in grid cells, independent of the drawing backend.

/// Baseline distance between consecutive rows, in multiples of the text size.
pub(crate) const LEADING: f64 = 1.15;

pub(crate) const SECONDARY: f64 = 0.67;
pub(crate) const COMPACT: f64 = 0.9;
pub(crate) const STOP: f64 = 1.2;
pub(crate) const HUB: f64 = 1.44;

// Keep small labels clear of the legacy lane envelope. Cap very large
// slider settings so that parallel services still fit on their platforms.
pub(crate) fn pitch(size: f64) -> f64 {
    (size * (2. / 3.)).clamp(0.16, 0.24)
}

/// Height of the box reserved for a station name, including its clearance.
pub(crate) fn name_height(rows: usize, text_size: f64) -> f64 {
    (1.1 + LEADING * rows.saturating_sub(1) as f64) * text_size
}

pub(crate) fn cjk(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11ff | 0x2e80..=0xa4cf | 0xa960..=0xa97f | 0xac00..=0xd7ff |
        0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff01..=0xff60 | 0x20000..=0x323af)
}

// Keep a half-em floor for a row of narrow Latin letters. Apply the
// floor to the whole row so that wide and narrow glyphs can balance.
pub(crate) fn em(c: char) -> f64 {
    match c {
        '\u{300}'..='\u{36f}' | '\u{fe00}'..='\u{fe0f}' => 0.,
        _ if cjk(c) => 1.,
        _ => 0.5,
    }
}

pub(crate) fn advance(c: char) -> f64 {
    match c {
        '\u{200b}'..='\u{200d}' => 0.,
        _ if em(c) != 0.5 => em(c),
        _ if c as u32 >= 0x1f000 => 1.,
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '!' | '\'' | '’' | '|' | ' ' => 0.28,
        't' | 'f' | 'r' | '-' | '(' | ')' | '/' => 0.4,
        'M' | 'W' | '@' | '%' => 0.94,
        'm' | 'w' => 0.84,
        _ if c.is_uppercase() => 0.7,
        _ if c.is_numeric() => 0.63,
        _ => 0.56,
    }
}

/// Estimate the width of one row in grid cells.
pub fn text_width(text: &str, text_size: f64) -> f64 {
    text.chars().map(advance).sum::<f64>().max(text.chars().map(em).sum()) * text_size
}
