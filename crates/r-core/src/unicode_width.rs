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
