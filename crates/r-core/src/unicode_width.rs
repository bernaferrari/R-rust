//! Display columns in GNU R's default UTF-8 locale (rlocale.c, Ri18n_wcwidth).

mod tables;

fn contains(intervals: &[(u32, u32)], point: u32) -> bool {
    let end = intervals.partition_point(|&(first, _)| first <= point);
    end > 0 && point <= intervals[end - 1].1
}

/// Width of decoded text. Printing calls this after escaping the displayed text.
pub fn display_width(text: &str) -> usize {
    text.chars()
        .map(|ch| match ch {
            ' '..='~' => 1,
            _ if contains(tables::WIDE, ch as u32) => 2,
            _ if contains(tables::ZERO, ch as u32) => 0,
            _ => 1,
        })
        .sum()
}

/// wcwidth of one scalar in GNU's UTF-8 locale exactly — None when the
/// character is unprintable precisely as wcwidth's -1 arranges, so a
/// wcswidth-style measure over a run containing it fails wholesale.
pub fn print_columns(ch: char) -> Option<usize> {
    match ch {
        '\0' => Some(0),
        c if (c as u32) < 0x20 => None,
        c if (0x7f..0xa0).contains(&(c as u32)) => None,
        ' '..='~' => Some(1),
        c if contains(tables::WIDE, c as u32) => Some(2),
        c if contains(tables::ZERO, c as u32) => Some(0),
        _ => Some(1),
    }
}
