//! GNU's strptime exactly as datetime.c arranges — format-directed parsing
//! into the POSIXlt broken-down shape: directive scanning with C-locale
//! names, day-of-year and week reconciliation, fraction-of-second %OS
//! forms, zone-offset conversion, and the POSIXlt list assembly with its
//! classes and tzone attribute.

use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

/// One parsed field set — every slot optional exactly as the directive
/// scan arranges, reconciliation deciding the final broken-down shape.
#[derive(Default, Clone)]
struct Raw {
    year: Option<i64>, // full year with century
    mon: Option<i64>,  // 1-based month as parsed
    mday: Option<i64>,
    hour: Option<i64>,
    min: Option<i64>,
    sec: Option<f64>,
    wday: Option<i64>, // 0 = Sunday
    yday: Option<i64>, // 1-based day-of-year as parsed
    week_u: Option<i64>,
    week_w: Option<i64>,
    hour12: Option<i64>,
    pm: Option<bool>,
    gmtoff: Option<i64>, // seconds east of Greenwich as parsed by %z
    inf_sec: bool,
    /// %OS uses strtod: a consumed numeric outside GNU's accepted range
    /// leaves tm_sec missing and poisons the row, unlike a non-numeric
    /// input for which strtod itself answers zero without consuming.
    sec_invalid: bool,
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_year(year: i64) -> i64 {
    if is_leap(year) { 366 } else { 365 }
}

const WD_FULL: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const WD_ABBR: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MON_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const MON_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Case-insensitive prefix match against the name table exactly as glibc's
/// strptime arranges — the longest matching name wins, abbreviations
/// matching their own entries first.
fn match_name(input: &[u8], names: &[&str]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for (idx, name) in names.iter().enumerate() {
        let nb = name.as_bytes();
        if input.len() >= nb.len() {
            let mut ok = true;
            for (k, ch) in nb.iter().enumerate() {
                if !input[k].eq_ignore_ascii_case(ch) {
                    ok = false;
                    break;
                }
            }
            if ok && best.map(|(_, l)| nb.len() > l).unwrap_or(true) {
                best = Some((idx, nb.len()));
            }
        }
    }
    best
}

fn read_int(input: &[u8], pos: usize, max_digits: usize) -> Option<(i64, usize)> {
    let mut value: i64 = 0;
    let mut count = 0;
    while pos + count < input.len() && count < max_digits && input[pos + count].is_ascii_digit() {
        value = value * 10 + (input[pos + count] - b'0') as i64;
        count += 1;
    }
    if count == 0 {
        None
    } else {
        Some((value, count))
    }
}

/// Scan one input string against the format exactly as glibc's directive
/// loop arranges. None answers the all-NA row.
fn scan(input: &str, format: &str) -> Option<Raw> {
    let inp = input.as_bytes();
    let fmt = format.as_bytes();
    let mut raw = Raw::default();
    let mut ip = 0usize;
    let mut fp = 0usize;
    while fp < fmt.len() {
        let c = fmt[fp];
        if c == b'%' {
            fp += 1;
            if fp >= fmt.len() {
                return None;
            }
            // %OSn is R's output-precision spelling. For input GNU reads
            // the seconds with strtod at full precision and the single
            // precision digit rides the directive spelling rather than
            // truncating the input or matching as a literal.
            if fmt[fp] == b'O' && fp + 1 < fmt.len() && fmt[fp + 1] == b'S' {
                fp += 2;
                if fp < fmt.len() && fmt[fp].is_ascii_digit() {
                    fp += 1;
                }
                scan_os_sec(inp, &mut ip, &mut raw);
                continue;
            }
            let d = fmt[fp];
            fp += 1;
            match d {
                b'%' => {
                    if ip >= inp.len() || inp[ip] != b'%' {
                        return None;
                    }
                    ip += 1;
                }
                b'Y' => {
                    let (v, n) = read_int(inp, ip, 8)?;
                    raw.year = Some(v);
                    ip += n;
                }
                b'y' => {
                    let (v, n) = read_int(inp, ip, 2)?;
                    // glibc's pivot exactly: 69-99 read 1969-1999, 00-68 read 2000-2068.
                    raw.year = Some(if v >= 69 { 1900 + v } else { 2000 + v });
                    ip += n;
                }
                b'm' => {
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.mon = Some(v);
                    ip += n;
                }
                b'd' | b'e' => {
                    if d == b'e' && ip < inp.len() && inp[ip] == b' ' {
                        ip += 1;
                    }
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.mday = Some(v);
                    ip += n;
                }
                b'H' => {
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.hour = Some(v);
                    ip += n;
                }
                b'M' => {
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.min = Some(v);
                    ip += n;
                }
                b'S' => {
                    scan_sec(inp, &mut ip, &mut raw, None)?;
                }
                b'w' => {
                    let (v, n) = read_int(inp, ip, 1)?;
                    raw.wday = Some(v);
                    ip += n;
                }
                b'j' => {
                    let (v, n) = read_int(inp, ip, 3)?;
                    raw.yday = Some(v);
                    ip += n;
                }
                b'U' => {
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.week_u = Some(v);
                    ip += n;
                }
                b'W' => {
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.week_w = Some(v);
                    ip += n;
                }
                b'I' => {
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.hour12 = Some(v);
                    ip += n;
                }
                b'p' => {
                    let rest = &inp[ip.min(inp.len())..];
                    if rest.len() >= 2 {
                        let pair = [rest[0].to_ascii_lowercase(), rest[1].to_ascii_lowercase()];
                        if pair == *b"am" {
                            raw.pm = Some(false);
                            ip += 2;
                        } else if pair == *b"pm" {
                            raw.pm = Some(true);
                            ip += 2;
                        } else {
                            return None;
                        }
                    } else {
                        return None;
                    }
                }
                b'a' | b'A' => {
                    let rest = &inp[ip.min(inp.len())..];
                    let found = match_name(rest, &WD_FULL).or_else(|| match_name(rest, &WD_ABBR));
                    match found {
                        Some((idx, len)) => {
                            raw.wday = Some(idx as i64);
                            ip += len;
                        }
                        None => return None,
                    }
                }
                b'b' | b'B' | b'h' => {
                    let rest = &inp[ip.min(inp.len())..];
                    let found = match_name(rest, &MON_FULL).or_else(|| match_name(rest, &MON_ABBR));
                    match found {
                        Some((idx, len)) => {
                            raw.mon = Some(idx as i64 + 1);
                            ip += len;
                        }
                        None => return None,
                    }
                }
                b'z' => {
                    // RFC-822/GNU forms exactly: ±HHMM, ±HH:MM, or a bare Z.
                    if ip < inp.len() && (inp[ip] == b'Z' || inp[ip] == b'z') {
                        raw.gmtoff = Some(0);
                        ip += 1;
                    } else if ip < inp.len() && (inp[ip] == b'+' || inp[ip] == b'-') {
                        let sign = if inp[ip] == b'-' { -1i64 } else { 1i64 };
                        ip += 1;
                        let (hh, n1) = read_int(inp, ip, 2)?;
                        ip += n1;
                        let mm: i64;
                        if ip < inp.len() && inp[ip] == b':' {
                            ip += 1;
                            let (m, n2) = read_int(inp, ip, 2)?;
                            mm = m;
                            ip += n2;
                        } else {
                            let (m, n2) = read_int(inp, ip, 2).unwrap_or((0, 0));
                            mm = m;
                            ip += n2;
                        }
                        raw.gmtoff = Some(sign * (hh * 3600 + mm * 60));
                    } else {
                        return None;
                    }
                }
                b'n' | b't' => {
                    while ip < inp.len() && inp[ip].is_ascii_whitespace() {
                        ip += 1;
                    }
                }
                _ => {
                    // Unsupported directives consume nothing and fail the row
                    // exactly as glibc's unknown-directive return arranges.
                    return None;
                }
            }
        } else if c.is_ascii_whitespace() {
            // Format whitespace matches zero or more input whitespace exactly.
            fp += 1;
            while ip < inp.len() && inp[ip].is_ascii_whitespace() {
                ip += 1;
            }
        } else {
            if ip >= inp.len() || inp[ip] != c {
                return None;
            }
            ip += 1;
            fp += 1;
        }
    }
    // glibc strptime returns a pointer to the first unparsed byte rather
    // than failing when input remains after the final directive. R's
    // strptime/as.Date lattice ignores that trailing suffix, so a date
    // prefix followed by a time or other bytes still parses its date.
    Some(raw)
}

/// Seconds scanning with fraction exactly as %OS arranges — the bare "Inf"
/// spelling answering positive infinity, fraction digits bounded by the
/// count form when present. True answers success.
fn scan_sec(inp: &[u8], ip: &mut usize, raw: &mut Raw, frac_digits: Option<usize>) -> Option<()> {
    let rest = &inp[(*ip).min(inp.len())..];
    if rest.len() >= 3 && rest[..3].eq_ignore_ascii_case(b"inf") {
        raw.sec = Some(f64::INFINITY);
        raw.inf_sec = true;
        *ip += 3;
        return Some(());
    }
    let (v, n) = read_int(inp, *ip, 2)?;
    let mut sec = v as f64;
    *ip += n;
    if *ip < inp.len() && inp[*ip] == b'.' {
        *ip += 1;
        let mut frac = 0f64;
        let mut scale = 0.1f64;
        let mut count = 0usize;
        let cap = frac_digits.unwrap_or(6);
        while *ip < inp.len() && inp[*ip].is_ascii_digit() && count < cap {
            frac += (inp[*ip] - b'0') as f64 * scale;
            scale /= 10.0;
            count += 1;
            *ip += 1;
        }
        sec += frac;
    }
    raw.sec = Some(sec);
    Some(())
}

/// %OS seconds scanning exactly as GNU's strtod arrangement: leading
/// whitespace, signs, fractional digits and exponents all belong to the
/// numeric conversion; a non-numeric input answers zero without consuming,
/// while a consumed numeric outside the seconds range leaves tm_sec
/// missing and poisons the row. Unlike %S, the integer part is not capped
/// at two digits — this is why "100" is invalid rather than read as "10".
fn scan_os_sec(inp: &[u8], ip: &mut usize, raw: &mut Raw) {
    let start = *ip;
    let rest = &inp[start.min(inp.len())..];
    // R's strptime wrapper special-cases the exact capitalized infinite
    // spellings after the internal parse. Keeping that lattice here also
    // preserves its isdst = -1 shape; lower-case infinites are merely
    // strtod non-finite numerics and do not receive the override.
    if rest.len() >= 3 && &rest[..3] == b"Inf" {
        raw.sec = Some(f64::INFINITY);
        raw.inf_sec = true;
        *ip += 3;
        return;
    }
    if rest.len() >= 4 && &rest[..4] == b"-Inf" {
        raw.sec = Some(f64::NEG_INFINITY);
        raw.inf_sec = true;
        *ip += 4;
        return;
    }

    let mut p = start;
    while p < inp.len() && inp[p].is_ascii_whitespace() {
        p += 1;
    }
    let number_start = p;
    if p < inp.len() && (inp[p] == b'+' || inp[p] == b'-') {
        p += 1;
    }
    let digits_start = p;
    while p < inp.len() && inp[p].is_ascii_digit() {
        p += 1;
    }
    let before_digits = p - digits_start;
    let mut after_digits = 0usize;
    if p < inp.len() && inp[p] == b'.' {
        let frac_start = p + 1;
        let mut q = frac_start;
        while q < inp.len() && inp[q].is_ascii_digit() {
            q += 1;
        }
        after_digits = q - frac_start;
        if before_digits > 0 || after_digits > 0 {
            p = q;
        }
    }
    let mut end = start;
    let mut value = 0.0;
    if before_digits > 0 || after_digits > 0 {
        if p < inp.len() && (inp[p] == b'e' || inp[p] == b'E') {
            let exp_mark = p;
            let mut q = p + 1;
            if q < inp.len() && (inp[q] == b'+' || inp[q] == b'-') {
                q += 1;
            }
            let exp_digits = q;
            while q < inp.len() && inp[q].is_ascii_digit() {
                q += 1;
            }
            if q > exp_digits {
                p = q;
            } else {
                p = exp_mark;
            }
        }
        end = p;
        if let Ok(text) = std::str::from_utf8(&inp[number_start..end]) {
            value = text.parse::<f64>().unwrap_or(0.0);
        }
    } else {
        // strtod also recognizes infinity and NaN spellings. They never
        // satisfy GNU's finite seconds range, but consuming them matters
        // when further format directives follow.
        let tail = &inp[number_start..];
        let lower_sign_len = if tail.first() == Some(&b'+') || tail.first() == Some(&b'-') {
            1
        } else {
            0
        };
        let word = &tail[lower_sign_len..];
        let special_len = if word.len() >= 8 && word[..8].eq_ignore_ascii_case(b"infinity") {
            Some(8)
        } else if word.len() >= 3
            && (word[..3].eq_ignore_ascii_case(b"inf") || word[..3].eq_ignore_ascii_case(b"nan"))
        {
            Some(3)
        } else {
            None
        };
        if let Some(len) = special_len {
            end = number_start + lower_sign_len + len;
            let negative = tail.first() == Some(&b'-');
            value = if word[..3].eq_ignore_ascii_case(b"nan") {
                f64::NAN
            } else if negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
    }

    if end == start {
        raw.sec = Some(0.0);
    } else if value.is_finite() && (0.0..=61.0).contains(&value) {
        raw.sec = Some(value);
    } else {
        raw.sec_invalid = true;
    }
    *ip = end;
}

/// The broken-down result — NA rows carry every component NA exactly as
/// GNU's failed-parse shape arranges.
pub struct Broken {
    pub sec: f64,
    pub min: i64,
    pub hour: i64,
    pub mday: i64,
    pub mon: i64,  // 0-based
    pub year: i64, // years since 1900
    pub wday: i64,
    pub yday: i64, // 0-based
    pub isdst: i64,
    pub gmtoff: f64,
    /// The exact zone component when a %z override fixes it (empty for a
    /// non-UTC target exactly as GNU arranges); None derives the target
    /// zone's seasonal abbreviation in assemble.
    pub zone_override: Option<String>,
    pub valid: bool,
    pub has_date: bool,
}

const NA_I: i64 = i64::MIN;
// GNU's NA arrangement exactly — missing times carry the canonical NA
// payload exactly as the bit lattice arranges, NaN remaining distinct.
const NA_F: f64 = f64::from_bits(r_core::object::NA_REAL_BITS);

/// Reconcile one row exactly as GNU's post-scan logic arranges: range
/// validation, %j filling, week reconciliation, weekday/day-of-year
/// derivation, and the zone-offset conversion.
fn reconcile(raw: &Raw, today: i64, warnings: &mut Vec<String>, zone: &str) -> Broken {
    let mut invalid = Broken {
        sec: NA_F,
        min: NA_I,
        hour: NA_I,
        mday: NA_I,
        mon: NA_I,
        year: NA_I,
        wday: NA_I,
        yday: NA_I,
        isdst: NA_I,
        gmtoff: NA_F,
        zone_override: None,
        valid: false,
        has_date: false,
    };
    // Inf seconds stand alone exactly as the r90409 shape arranges — the
    // parse succeeds with every other field untouched and isdst at -1.
    if raw.inf_sec {
        invalid.sec = raw.sec.unwrap_or(f64::INFINITY);
        invalid.isdst = -1;
        invalid.gmtoff = 0.0;
        invalid.valid = true;
        return invalid;
    }
    if raw.sec_invalid {
        return invalid;
    }
    let year = raw.year;
    let mut mon = raw.mon;
    let mut mday = raw.mday;

    // Range validation exactly as the scan-time rejects arrange.
    if let Some(m) = mon
        && !(1..=12).contains(&m)
    {
        return invalid;
    }
    if let Some(d) = mday
        && !(1..=31).contains(&d)
    {
        return invalid;
    }
    if let Some(h) = raw.hour
        && !(0..=23).contains(&h)
    {
        return invalid;
    }
    if let Some(mi) = raw.min
        && !(0..=59).contains(&mi)
    {
        return invalid;
    }
    if let Some(s) = raw.sec
        && s.is_finite()
        && (s < 0.0 || s.floor() > 60.0)
    {
        // validate_tm checks the integer tm_sec field (0..=60); the
        // fractional lattice rides separately, so 60.999 is valid while
        // 61.0 is not.
        return invalid;
    }
    if let Some(h) = raw.hour12
        && !(1..=12).contains(&h)
    {
        return invalid;
    }
    if let Some(w) = raw.wday
        && !(0..=6).contains(&w)
    {
        return invalid;
    }

    // %j fills month and day exactly as glibc arranges, the leap-year
    // boundary deciding the maximum. GNU's warning lattice exactly as
    // Rstrptime.h arranges — the year-bearing day-of-year parse beyond
    // the leap-aware maximum warning once per row exactly as the
    // scan-time arrangement arranges, month and day left unfilled only
    // when both already rode the input.
    if let (Some(y), Some(j)) = (year, raw.yday) {
        let both_present = raw.mon.is_some() && raw.mday.is_some();
        if !both_present && raw.wday.is_none() && j > days_in_year(y) {
            warnings.push(format!("day-of-year {} in year {} is invalid", j, y));
        }
        if !both_present {
            if j >= 1 && j <= days_in_year(y) {
                let days = r_core::civil::days_from_civil(y, 1, 1) + (j - 1);
                let (_, m, d) = r_core::civil::civil_from_days(days);
                if raw.mon.is_none() {
                    mon = Some(m as i64);
                }
                if raw.mday.is_none() {
                    mday = Some(d as i64);
                }
            } else {
                // GNU's out-of-range arrangement exactly as Rstrptime.h
                // arranges — t_mon pinned past December so the derived
                // mday overshoots the month exactly as validate_tm's
                // correction lattice rejects, a parsed mday surviving
                // untouched when it rode the input.
                if raw.mon.is_none() {
                    mon = Some(12);
                }
                if raw.mday.is_none() {
                    let before_dec = if is_leap(y) { 335 } else { 334 };
                    mday = Some((j - 1) - before_dec + 1);
                }
            }
        }
    }

    // Week reconciliation exactly as GNU arranges: %U counts Sunday-first
    // weeks, %W Monday-first, the weekday pinning the day inside the week.
    if let (Some(y), Some(wd)) = (year, raw.wday) {
        if let Some(w) = raw.week_u {
            if !(0..=53).contains(&w) {
                return invalid;
            }
            let jan1 = r_core::civil::days_from_civil(y, 1, 1);
            let jan1_wd = r_core::civil::weekday_of(jan1) as i64; // 0 = Sunday exactly as weekday_of arranges
            // first Sunday's 0-based yday: days ahead of Jan 1.
            let first_sun = (7 - jan1_wd) % 7;
            let mut yday0 = first_sun + (w - 1) * 7 + wd;
            if yday0 < 0 {
                yday0 += 7;
            }
            if yday0 >= 0 && yday0 < days_in_year(y) {
                let days = jan1 + yday0;
                let (_, m, d) = r_core::civil::civil_from_days(days);
                mon = Some(m as i64);
                mday = Some(d as i64);
            }
        } else if let Some(w) = raw.week_w {
            if !(0..=53).contains(&w) {
                return invalid;
            }
            let jan1 = r_core::civil::days_from_civil(y, 1, 1);
            let jan1_wd = r_core::civil::weekday_of(jan1) as i64;
            // first Monday's 0-based yday.
            let first_mon = (8 - jan1_wd) % 7;
            let mut yday0 = first_mon + (w - 1) * 7 + wd - 1;
            if yday0 < 0 {
                yday0 += 7;
            }
            if yday0 >= 0 && yday0 < days_in_year(y) {
                let days = jan1 + yday0;
                let (_, m, d) = r_core::civil::civil_from_days(days);
                mon = Some(m as i64);
                mday = Some(d as i64);
            }
        }
    }

    // GNU's current-date fill exactly as glibc's untouched-fields
    // arrangement composes — a parse carrying only clock components
    // reading today's date exactly as R's strptime arranges.
    let mut year = year;
    let has_time =
        raw.hour.is_some() || raw.min.is_some() || raw.sec.is_some() || raw.hour12.is_some();
    if year.is_none()
        && mon.is_none()
        && mday.is_none()
        && raw.yday.is_none()
        && raw.week_u.is_none()
        && raw.week_w.is_none()
        && has_time
    {
        let (cy, cm, cd) = r_core::civil::civil_from_days(today);
        year = Some(cy);
        mon = Some(cm as i64);
        mday = Some(cd as i64);
    }

    let has_date = year.is_some() && mon.is_some() && mday.is_some();

    // Hour reconciliation: %I with %p exactly as glibc arranges — 12 AM
    // midnight, 12 PM noon.
    let mut hour = raw.hour.unwrap_or(0);
    if let Some(h12) = raw.hour12 {
        hour = match raw.pm {
            Some(true) => {
                if h12 == 12 {
                    12
                } else {
                    h12 + 12
                }
            }
            Some(false) => {
                if h12 == 12 {
                    0
                } else {
                    h12
                }
            }
            None => h12,
        };
    }
    let min = raw.min.unwrap_or(0);
    let sec = raw.sec.unwrap_or(0.0);

    let mut out = Broken {
        sec,
        min,
        hour,
        mday: mday.unwrap_or(0),
        mon: mon.map(|m| m - 1).unwrap_or(0),
        year: year.map(|y| y - 1900).unwrap_or(0),
        wday: NA_I,
        yday: NA_I,
        isdst: if has_date { 0 } else { -1 },
        gmtoff: 0.0,
        zone_override: None,
        valid: true,
        has_date,
    };

    if has_date {
        let days = r_core::civil::days_from_civil(
            year.unwrap(),
            mon.unwrap() as u32,
            mday.unwrap() as u32,
        );
        if r_core::civil::civil_from_days(days)
            != (year.unwrap(), mon.unwrap() as u32, mday.unwrap() as u32)
        {
            return invalid;
        }
        out.wday = r_core::civil::weekday_of(days) as i64;
        let jan1 = r_core::civil::days_from_civil(year.unwrap(), 1, 1);
        out.yday = days - jan1;
    } else {
        out.wday = raw.wday.unwrap_or(NA_I);
        if out.wday == NA_I && raw.wday.is_none() {
            out.wday = NA_I;
        }
        out.yday = NA_I;
    }

    // %z conversion exactly as GNU arranges: the parsed time reads as local
    // at the parsed offset, the instant then re-derived in the target zone —
    // shifting the clock and potentially the date. A parsed %z survives as
    // the element's integer gmtoff, while a non-UTC target leaves the zone
    // component empty exactly as GNU's strptime lattice arranges.
    if let Some(off) = raw.gmtoff {
        if off.abs() > 14 * 3600 {
            warnings.push("values for %z outside +/-1400 are an error".to_string());
            return invalid;
        }
        if has_date {
            let days = r_core::civil::days_from_civil(
                year.unwrap(),
                mon.unwrap() as u32,
                mday.unwrap() as u32,
            );
            let fraction = sec - sec.trunc();
            let local = days * 86400 + hour * 3600 + min * 60 + sec.trunc() as i64;
            let instant = local - off;
            let target_offset = tz_offset_at(zone, instant as f64 + fraction) as i64;
            let total = instant + target_offset;
            let ndays = total.div_euclid(86400);
            let rem = total.rem_euclid(86400);
            let (ny, nm, nd) = r_core::civil::civil_from_days(ndays);
            out.year = ny - 1900;
            out.mon = nm as i64 - 1;
            out.mday = nd as i64;
            out.hour = rem / 3600;
            out.min = (rem % 3600) / 60;
            out.sec = (rem % 60) as f64 + fraction;
            out.wday = r_core::civil::weekday_of(ndays) as i64;
            let jan1 = r_core::civil::days_from_civil(ny, 1, 1);
            out.yday = ndays - jan1;
            out.isdst = i64::from(zone_isdst_at(zone, instant as f64 + fraction));
        }
        out.zone_override = Some(if exact_scalar_zero_zone(zone) {
            zone.to_string()
        } else {
            String::new()
        });
        out.gmtoff = if exact_scalar_zero_zone(zone) {
            0.0
        } else {
            off as f64
        };
    } else if has_date {
        // Without %z GNU leaves gmtoff unknown for the zoneinfo lattice —
        // even though the seasonal isdst flag and zone abbreviation are
        // known — while the exact UTC/GMT spellings carry their zero offset.
        let days = r_core::civil::days_from_civil(
            year.unwrap(),
            mon.unwrap() as u32,
            mday.unwrap() as u32,
        );
        let local_epoch = (days * 86400 + hour * 3600 + min * 60 + sec.trunc() as i64) as f64;
        out.isdst = i64::from(zone_isdst_at(zone, local_epoch));
        out.gmtoff = if exact_scalar_zero_zone(zone) {
            0.0
        } else {
            NA_F
        };
        if zone_eras(zone).is_some()
            && let Some(abbrev) = zone_abbrev_at(zone, local_epoch)
        {
            // The era-aware element abbreviation exactly as GNU's strptime
            // arranges — an 1848 EST5EDT reading surfacing LMT even though
            // the tzone attribute carries the modern EST/EDT pair.
            out.zone_override = Some(abbrev);
        }
    }

    if year.is_none()
        && mon.is_none()
        && mday.is_none()
        && raw.yday.is_none()
        && raw.week_u.is_none()
        && raw.week_w.is_none()
        && raw.sec.is_none()
        && raw.hour.is_none()
        && raw.hour12.is_none()
    {
        // Nothing parsed at all — the row is NA exactly as GNU arranges.
        return invalid;
    }
    out.valid = true;
    out
}

/// The POSIXlt assembly exactly as GNU arranges — eleven named components
/// in the documented order, the class pair and the tzone attribute.
///
/// Decompose epoch seconds into the broken-down shape exactly as POSIXct
/// conversion arranges: civil date from the day count, clock time from the
/// remainder, weekday and day-of-year derived.
/// GNU's zone-offset lattice exactly — the Etc/GMT±n zones carry the
/// POSIX sign inversion (GMT-5 reading five hours EAST of Greenwich),
/// UTC and its spellings reading zero exactly as the tz database
/// arranges. Unknown zones read zero — the UTC fallback GNU documents
/// for unresolvable names.
pub fn session_zone(heap: &Heap) -> String {
    match heap.io.env_vars.get("TZ") {
        Some(Some(zone)) => zone.clone(),
        Some(None) => String::new(),
        None => std::env::var("TZ").unwrap_or_default(),
    }
}

/// The nth weekday of a month exactly as the civil lattice arranges —
/// nth 1-based, weekday 0 Sunday. Used by the DST rule lattice.
fn nth_weekday_of_month(year: i64, month: u32, weekday: i64, nth: i64) -> i64 {
    let first = r_core::civil::days_from_civil(year, month, 1);
    let first_wd = r_core::civil::weekday_of(first) as i64;
    let ahead = (weekday - first_wd).rem_euclid(7);
    first + ahead + (nth - 1) * 7
}

/// The last weekday of a month exactly as the civil lattice arranges.
fn last_weekday_of_month(year: i64, month: u32, weekday: i64) -> i64 {
    let next = if month == 12 {
        r_core::civil::days_from_civil(year + 1, 1, 1)
    } else {
        r_core::civil::days_from_civil(year, month + 1, 1)
    };
    let last = next - 1;
    let last_wd = r_core::civil::weekday_of(last) as i64;
    last - (last_wd - weekday).rem_euclid(7)
}

const EASTERN_ZONES: &[&str] = &["America/Montreal", "America/New_York", "US/Eastern"];
const CENTRAL_EUROPEAN_ZONES: &[&str] = &["Europe/Amsterdam"];

const TABLE_ZONE_NAMES: &[&str] = &[
    "Africa/Cairo",
    "Africa/Conakry",
    "Africa/Monrovia",
    "America/Jamaica",
    "America/Toronto",
    "Asia/Calcutta",
    "Asia/Hebron",
    "Asia/Kolkata",
    "Asia/Seoul",
    "Asia/Shanghai",
    "Asia/Singapore",
    "Asia/Tokyo",
    "Australia/Adelaide",
    "Australia/Melbourne",
    "Australia/Sydney",
    "CET",
    "Canada/Mountain",
    "Canada/Newfoundland",
    "EST",
    "EST5EDT",
    "Europe/Berlin",
    "Europe/Brussels",
    "Europe/Copenhagen",
    "Europe/Dublin",
    "Europe/Kyiv",
    "Europe/London",
    "Europe/Madrid",
    "Europe/Moscow",
    "Europe/Paris",
    "Europe/Rome",
    "Europe/Stockholm",
    "Europe/Vienna",
    "Europe/Zurich",
    "NZ",
    "Navajo",
    "Pacific/Auckland",
    "Pacific/Fiji",
    "Pacific/Kiritimati",
    "US/Central",
];

/// The table-driven zones exactly as the pinned oracle's tz lattice
/// arranges — historical transition tables extracted directly from the
/// pinned GNU oracle's zoneinfo database.
fn zone_eras(zone: &str) -> Option<&'static [crate::tztables::TzEra]> {
    Some(match zone {
        "Europe/London" => crate::tztables::LONDON,
        "Europe/Paris" => crate::tztables::PARIS,
        "Europe/Rome" => crate::tztables::ROME,
        "EST5EDT" => crate::tztables::EST5EDT,
        "Australia/Adelaide" => crate::tztables::ADELAIDE,
        "Australia/Melbourne" => crate::tztables::MELBOURNE,
        "Europe/Vienna" => crate::tztables::VIENNA,
        "Africa/Monrovia" => crate::tztables::MONROVIA,
        "Pacific/Fiji" => crate::tztables::FIJI,
        "Pacific/Kiritimati" => crate::tztables::KIRITIMATI,
        "Pacific/Auckland" | "NZ" => crate::tztables::AUCKLAND,
        "Africa/Cairo" => crate::tztables::CAIRO,
        "Africa/Conakry" => crate::tztables::CONAKRY,
        "America/Jamaica" => crate::tztables::JAMAICA,
        "America/Toronto" => crate::tztables::TORONTO,
        "Asia/Kolkata" | "Asia/Calcutta" => crate::tztables::KOLKATA,
        "Asia/Hebron" => crate::tztables::HEBRON,
        "Asia/Seoul" => crate::tztables::SEOUL,
        "Asia/Shanghai" => crate::tztables::SHANGHAI,
        "Asia/Singapore" => crate::tztables::SINGAPORE,
        "Asia/Tokyo" => crate::tztables::TOKYO,
        "Australia/Sydney" => crate::tztables::SYDNEY,
        "CET" => crate::tztables::CET,
        "EST" => crate::tztables::EST,
        "Europe/Berlin" => crate::tztables::BERLIN,
        "Europe/Brussels" => crate::tztables::BRUSSELS,
        "Europe/Copenhagen" => crate::tztables::COPENHAGEN,
        "Europe/Dublin" => crate::tztables::DUBLIN,
        "Europe/Kyiv" => crate::tztables::KYIV,
        "Europe/Madrid" => crate::tztables::MADRID,
        "Europe/Moscow" => crate::tztables::MOSCOW,
        "Europe/Stockholm" => crate::tztables::STOCKHOLM,
        "Europe/Zurich" => crate::tztables::ZURICH,
        "Canada/Newfoundland" => crate::tztables::NEWFOUNDLAND,
        "Canada/Mountain" => crate::tztables::CANADA_MOUNTAIN,
        "Navajo" => crate::tztables::NAVAJO,
        "US/Central" => crate::tztables::US_CENTRAL,
        _ => return None,
    })
}

/// A POSIX `M<month>.<week>.<weekday>/<time_secs>` transition specification.
/// `week == 5` selects the last occurrence of `weekday` (0 = Sun .. 6 = Sat)
/// in `month` (1..=12); `time_secs` is seconds after midnight local time of
/// the pre-transition offset (allowing values like 0, 7200, 86400, 180000).
#[derive(Clone, Copy)]
struct PosixRule {
    month: u32,
    week: u32,
    weekday: i64,
    time_secs: i64,
}

impl PosixRule {
    const fn new(month: u32, week: u32, weekday: i64, time_secs: i64) -> Self {
        Self {
            month,
            week,
            weekday,
            time_secs,
        }
    }

    fn utc_epoch(self, year: i64, pre_offset: i32) -> f64 {
        let day = if self.week >= 5 {
            last_weekday_of_month(year, self.month, self.weekday)
        } else {
            nth_weekday_of_month(year, self.month, self.weekday, i64::from(self.week))
        };
        (day * 86400 + self.time_secs - i64::from(pre_offset)) as f64
    }
}

/// The POSIX tail rule a table zone extrapolates past its final extracted
/// transition exactly as the tzif footer arranges.
enum Tail {
    Seasonal {
        std: i32,
        dst: i32,
        std_ab: &'static str,
        dst_ab: &'static str,
        start: PosixRule,
        end: PosixRule,
    },
    Fixed {
        off: i32,
        ab: &'static str,
    },
}

fn zone_tail(zone: &str) -> Option<Tail> {
    const US_START: PosixRule = PosixRule::new(3, 2, 0, 7200);
    const US_END: PosixRule = PosixRule::new(11, 1, 0, 7200);
    const AU_START: PosixRule = PosixRule::new(10, 1, 0, 7200);
    const AU_END: PosixRule = PosixRule::new(4, 1, 0, 10800);
    const NZ_START: PosixRule = PosixRule::new(9, 5, 0, 7200);
    const NZ_END: PosixRule = PosixRule::new(4, 1, 0, 10800);
    Some(match zone {
        "Europe/London" => Tail::Seasonal {
            std: 0,
            dst: 3600,
            std_ab: "GMT",
            dst_ab: "BST",
            start: PosixRule::new(3, 5, 0, 3600),
            end: PosixRule::new(10, 5, 0, 7200),
        },
        "Europe/Dublin" => Tail::Seasonal {
            std: 0,
            dst: 3600,
            std_ab: "GMT",
            dst_ab: "IST",
            start: PosixRule::new(3, 5, 0, 3600),
            end: PosixRule::new(10, 5, 0, 7200),
        },
        "Europe/Paris" | "Europe/Rome" | "Europe/Vienna" | "CET" | "Europe/Berlin"
        | "Europe/Brussels" | "Europe/Copenhagen" | "Europe/Madrid" | "Europe/Stockholm"
        | "Europe/Zurich" => Tail::Seasonal {
            std: 3600,
            dst: 7200,
            std_ab: "CET",
            dst_ab: "CEST",
            start: PosixRule::new(3, 5, 0, 7200),
            end: PosixRule::new(10, 5, 0, 10800),
        },
        "Europe/Kyiv" => Tail::Seasonal {
            std: 7200,
            dst: 10800,
            std_ab: "EET",
            dst_ab: "EEST",
            start: PosixRule::new(3, 5, 0, 10800),
            end: PosixRule::new(10, 5, 0, 14400),
        },
        "EST5EDT" | "America/Toronto" => Tail::Seasonal {
            std: -18000,
            dst: -14400,
            std_ab: "EST",
            dst_ab: "EDT",
            start: US_START,
            end: US_END,
        },
        "US/Central" => Tail::Seasonal {
            std: -21600,
            dst: -18000,
            std_ab: "CST",
            dst_ab: "CDT",
            start: US_START,
            end: US_END,
        },
        "Navajo" => Tail::Seasonal {
            std: -25200,
            dst: -21600,
            std_ab: "MST",
            dst_ab: "MDT",
            start: US_START,
            end: US_END,
        },
        "Canada/Newfoundland" => Tail::Seasonal {
            std: -12600,
            dst: -9000,
            std_ab: "NST",
            dst_ab: "NDT",
            start: US_START,
            end: US_END,
        },
        "Australia/Adelaide" => Tail::Seasonal {
            std: 34200,
            dst: 37800,
            std_ab: "ACST",
            dst_ab: "ACDT",
            start: AU_START,
            end: AU_END,
        },
        "Australia/Melbourne" | "Australia/Sydney" => Tail::Seasonal {
            std: 36000,
            dst: 39600,
            std_ab: "AEST",
            dst_ab: "AEDT",
            start: AU_START,
            end: AU_END,
        },
        "Pacific/Auckland" | "NZ" => Tail::Seasonal {
            std: 43200,
            dst: 46800,
            std_ab: "NZST",
            dst_ab: "NZDT",
            start: NZ_START,
            end: NZ_END,
        },
        "Africa/Cairo" => Tail::Seasonal {
            std: 7200,
            dst: 10800,
            std_ab: "EET",
            dst_ab: "EEST",
            start: PosixRule::new(4, 5, 5, 0),
            end: PosixRule::new(10, 5, 4, 86400),
        },
        "Asia/Hebron" => Tail::Seasonal {
            std: 7200,
            dst: 10800,
            std_ab: "EET",
            dst_ab: "EEST",
            start: PosixRule::new(3, 4, 4, 180000),
            end: PosixRule::new(10, 4, 4, 180000),
        },
        "Africa/Monrovia" | "Africa/Conakry" => Tail::Fixed { off: 0, ab: "GMT" },
        "Pacific/Fiji" => Tail::Fixed {
            off: 43200,
            ab: "+12",
        },
        "Pacific/Kiritimati" => Tail::Fixed {
            off: 50400,
            ab: "+14",
        },
        "America/Jamaica" | "EST" => Tail::Fixed {
            off: -18000,
            ab: "EST",
        },
        "Asia/Kolkata" | "Asia/Calcutta" => Tail::Fixed {
            off: 19800,
            ab: "IST",
        },
        "Asia/Seoul" => Tail::Fixed {
            off: 32400,
            ab: "KST",
        },
        "Asia/Shanghai" => Tail::Fixed {
            off: 28800,
            ab: "CST",
        },
        "Asia/Singapore" => Tail::Fixed {
            off: 28800,
            ab: "+08",
        },
        "Asia/Tokyo" => Tail::Fixed {
            off: 32400,
            ab: "JST",
        },
        "Europe/Moscow" => Tail::Fixed {
            off: 10800,
            ab: "MSK",
        },
        "Canada/Mountain" => Tail::Fixed {
            off: -21600,
            ab: "CST",
        },
        _ => return None,
    })
}

/// The tail-rule era at a post-table instant exactly as the tzcode
/// extrapolation arranges — the seasonal rule lattice applied forward
/// without a final transition.
fn tail_era_at(tail: &Tail, epoch: f64) -> (i32, &'static str, bool) {
    match tail {
        Tail::Fixed { off, ab } => (*off, ab, false),
        Tail::Seasonal {
            std,
            dst,
            std_ab,
            dst_ab,
            start,
            end,
        } => {
            let days = (epoch / 86400.0).floor() as i64;
            let (y, _, _) = r_core::civil::civil_from_days(days);
            let start_utc = start.utc_epoch(y, *std);
            let end_utc = end.utc_epoch(y, *dst);
            let in_dst = if start_utc < end_utc {
                epoch >= start_utc && epoch < end_utc
            } else {
                epoch >= start_utc || epoch < end_utc
            };
            if in_dst {
                (*dst, dst_ab, true)
            } else {
                (*std, std_ab, false)
            }
        }
    }
}

/// The table zone's era at the instant exactly as the extracted tz
/// lattice arranges — binary search through the transition table for
/// in-table instants, the POSIX tail rule past the final transition, the
/// initial era extended backward exactly as tzcode arranges.
fn table_era_at(zone: &str, epoch: f64) -> Option<(i32, &'static str, bool)> {
    let eras = zone_eras(zone)?;
    if !epoch.is_finite() {
        let first = &eras[0];
        return Some((first.offset, first.abbrev, first.isdst));
    }
    let last = eras.last().expect("zone eras never empty");
    if epoch >= last.start as f64 {
        let tail = zone_tail(zone)?;
        return Some(tail_era_at(&tail, epoch));
    }
    let key = epoch.floor() as i64;
    // Binary search for the final era whose start does not exceed the key.
    let mut lo = 0usize;
    let mut hi = eras.len();
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if eras[mid].start <= key {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let era = &eras[lo];
    Some((era.offset, era.abbrev, era.isdst))
}

/// GNU's era-aware zone abbreviation at the instant exactly as the
/// tzname lattice arranges — table zones reading their extracted
/// abbreviations, the rule lattice answering its standard/daylight pair.
pub(crate) fn zone_abbrev_at(zone: &str, epoch: f64) -> Option<String> {
    if let Some((_, abbrev, _)) = table_era_at(zone, epoch) {
        return Some(abbrev.to_string());
    }
    if exact_scalar_zero_zone(zone) {
        return Some(zone.to_string());
    }
    if let Some((standard, daylight)) = zone_abbrev_pair(zone) {
        let isdst = zone_isdst_at(zone, epoch);
        if isdst && !daylight.trim().is_empty() {
            return Some(daylight);
        }
        return Some(standard);
    }
    None
}

pub(crate) fn portable_zone_names() -> impl Iterator<Item = String> {
    TABLE_ZONE_NAMES
        .iter()
        .chain(EASTERN_ZONES)
        .chain(CENTRAL_EUROPEAN_ZONES)
        .chain(&[
            "Etc/GMT",
            "Etc/UTC",
            "Etc/Universal",
            "Etc/Zulu",
            "GMT",
            "UCT",
            "UTC",
            "Universal",
            "Zulu",
        ])
        .map(|zone| (*zone).to_owned())
        .chain((1..=12).map(|hour| format!("Etc/GMT+{hour}")))
        .chain((1..=14).map(|hour| format!("Etc/GMT-{hour}")))
}

/// GNU's zone offset at the instant exactly as the tz database arranges —
/// the fixed Etc zones carrying their POSIX inversion, the named zones
/// reading their DST rules: US zones spring forward the second Sunday of
/// March at 07:00 UTC and fall back the first Sunday of November at
/// 06:00 UTC exactly as the post-2007 rules arrange; Europe/Berlin reads
/// the EU lattice — the last Sundays of March and October at 01:00 UTC.
pub fn tz_offset_at(zone: &str, epoch: f64) -> f64 {
    match zone {
        _ if zone_eras(zone).is_some() => {
            // The extracted era lattice exactly — in-table instants reading
            // their recorded offset, post-table instants extrapolating the
            // POSIX tail rule exactly as tzcode arranges.
            match table_era_at(zone, epoch) {
                Some((offset, _, _)) => offset as f64,
                None => 0.0,
            }
        }
        _ if EASTERN_ZONES.contains(&zone) => {
            if !epoch.is_finite() {
                return -18000.0;
            }
            let days = (epoch / 86400.0).floor() as i64;
            let (y, _, _) = r_core::civil::civil_from_days(days);
            let mar = nth_weekday_of_month(y, 3, 0, 2);
            let nov = nth_weekday_of_month(y, 11, 0, 1);
            let start = mar as f64 * 86400.0 + 7.0 * 3600.0;
            let end = nov as f64 * 86400.0 + 6.0 * 3600.0;
            if epoch >= start && epoch < end {
                -14400.0
            } else {
                -18000.0
            }
        }
        _ if CENTRAL_EUROPEAN_ZONES.contains(&zone) => {
            if !epoch.is_finite() {
                return 3600.0;
            }
            let days = (epoch / 86400.0).floor() as i64;
            let (y, _, _) = r_core::civil::civil_from_days(days);
            let mar = last_weekday_of_month(y, 3, 0);
            let oct = last_weekday_of_month(y, 10, 0);
            let start = mar as f64 * 86400.0 + 3600.0;
            let end = oct as f64 * 86400.0 + 3600.0;
            if epoch >= start && epoch < end {
                7200.0
            } else {
                3600.0
            }
        }
        _ => tz_offset_seconds(zone),
    }
}

pub fn tz_offset_seconds(zone: &str) -> f64 {
    match zone {
        "" | "UTC" | "GMT" | "UCT" | "Etc/UTC" | "Etc/GMT" | "Etc/Universal" | "Etc/Zulu"
        | "Zulu" | "Universal" => 0.0,
        _ => {
            if let Some(rest) = zone.strip_prefix("Etc/GMT") {
                if let Some(sign) = rest.strip_prefix('-')
                    && let Ok(h) = sign.parse::<f64>()
                {
                    return h * 3600.0;
                }
                if let Some(sign) = rest.strip_prefix('+')
                    && let Ok(h) = sign.parse::<f64>()
                {
                    return -h * 3600.0;
                }
                0.0
            } else {
                0.0
            }
        }
    }
}

/// Whether the zone is one of GNU's two spellings whose tzone attribute
/// stays scalar rather than expanding to the standard/DST abbreviation
/// triple. Etc/UTC and the other aliases do expand exactly as the oracle's
/// tz-shape lattice arranges.
fn exact_scalar_zero_zone(zone: &str) -> bool {
    matches!(zone, "UTC" | "GMT")
}

fn fixed_hour_abbrev(offset_seconds: f64) -> String {
    let hours = (offset_seconds / 3600.0).round() as i64;
    let sign = if hours < 0 { '-' } else { '+' };
    format!("{}{:02}", sign, hours.abs())
}

/// GNU's standard/DST abbreviation pair for the portable tz lattice. Zones
/// without summer time carry three spaces in the DST slot exactly as the
/// tzname arrangement surfaces the absent second abbreviation.
fn zone_abbrev_pair(zone: &str) -> Option<(String, String)> {
    // The table zones' abbreviation pair matches tzcode's tzname[0..1]:
    // seasonal tails use their std/dst spellings; fixed tails retain the
    // last historical DST abbreviation (or "   " when the zone never had DST).
    if let Some(tail) = zone_tail(zone) {
        return Some(match tail {
            Tail::Seasonal { std_ab, dst_ab, .. } => (std_ab.to_string(), dst_ab.to_string()),
            Tail::Fixed { ab, .. } => {
                let hist_dst = zone_eras(zone)
                    .and_then(|eras| eras.iter().rev().find(|e| e.isdst).map(|e| e.abbrev))
                    .unwrap_or("   ");
                (ab.to_string(), hist_dst.to_string())
            }
        });
    }
    if EASTERN_ZONES.contains(&zone) {
        return Some(("EST".to_string(), "EDT".to_string()));
    }
    if CENTRAL_EUROPEAN_ZONES.contains(&zone) {
        return Some(("CET".to_string(), "CEST".to_string()));
    }
    if matches!(
        zone,
        "UCT" | "Etc/UTC" | "Etc/Universal" | "Etc/Zulu" | "Universal" | "Zulu"
    ) {
        return Some(("UTC".to_string(), "   ".to_string()));
    }
    if zone == "Etc/GMT" {
        return Some(("GMT".to_string(), "   ".to_string()));
    }
    if let Some(rest) = zone.strip_prefix("Etc/GMT")
        && (rest.starts_with('-') || rest.starts_with('+'))
        && rest[1..].parse::<i64>().is_ok()
    {
        return Some((
            fixed_hour_abbrev(tz_offset_seconds(zone)),
            "   ".to_string(),
        ));
    }
    None
}

fn standard_offset(zone: &str) -> f64 {
    if let Some(tail) = zone_tail(zone) {
        match tail {
            Tail::Seasonal { std, .. } => std as f64,
            Tail::Fixed { off, .. } => off as f64,
        }
    } else if EASTERN_ZONES.contains(&zone) {
        -18000.0
    } else if CENTRAL_EUROPEAN_ZONES.contains(&zone) {
        3600.0
    } else {
        tz_offset_seconds(zone)
    }
}

/// Whether the instant rides the zone's daylight-saving rule exactly as the
/// portable post-2007 US and EU rule lattice arranges — the table zones
/// reading their extracted era flags, wartime double-summer and all.
pub(crate) fn zone_isdst_at(zone: &str, epoch: f64) -> bool {
    if zone_eras(zone).is_some() {
        return matches!(table_era_at(zone, epoch), Some((_, _, true)));
    }
    (EASTERN_ZONES.contains(&zone) || CENTRAL_EUROPEAN_ZONES.contains(&zone))
        && tz_offset_at(zone, epoch) != standard_offset(zone)
}

/// Resolve the UTC offset governing a local civil reading. Treating the
/// local reading as an instant gives the first estimate; refining once at
/// the resulting instant selects the seasonal side exactly as mktime's
/// iteration arranges away from the ambiguous transition hour.
pub(crate) fn tz_offset_for_local(zone: &str, local_epoch: f64) -> f64 {
    if !local_epoch.is_finite() {
        return tz_offset_at(zone, local_epoch);
    }
    let first = tz_offset_at(zone, local_epoch);
    tz_offset_at(zone, local_epoch - first)
}

/// Resolve a civil reading exactly as mktime's tm_isdst lattice does for
/// the portable zones. A civil clock reading ordinarily has one seasonal
/// interpretation, which is used even when a shallowly relabeled POSIXlt
/// carries a stale isdst flag. In the repeated autumn hour both readings
/// exist and tm_isdst chooses between them (negative choosing daylight
/// first, as GNU's mktime lattice does); in the missing spring hour no
/// reading exists. Element zone abbreviations and gmtoff never participate
/// in instant conversion — they are formatting metadata only.
pub(crate) fn tz_offset_for_local_isdst(zone: &str, local_epoch: f64, isdst: i64) -> Option<f64> {
    if !local_epoch.is_finite() {
        return Some(tz_offset_at(zone, local_epoch));
    }
    let standard = standard_offset(zone);
    let mut seasonal = EASTERN_ZONES.contains(&zone) || CENTRAL_EUROPEAN_ZONES.contains(&zone);
    let mut offsets: Vec<f64> = if seasonal {
        vec![standard + 3600.0, standard]
    } else {
        vec![standard]
    };
    if zone_eras(zone).is_some() {
        // The table lattice gathers the offsets whose eras overlap the
        // reading's neighbourhood exactly as mktime's candidate walk
        // arranges — single-offset eras answering themselves, seasonal
        // pairs ordering daylight-first exactly as the negative-isdst
        // lattice arranges. Center the probe window around the zone's
        // standard offset so far-east/far-west zones stay aligned on
        // transition days.
        let probe_deltas = [-7200.0, -3600.0, 0.0, 3600.0, 7200.0];
        let mut gathered: Vec<f64> = Vec::new();
        for delta in probe_deltas {
            if let Some((off, _, _)) = table_era_at(zone, local_epoch - (standard + delta)) {
                let off = off as f64;
                if !gathered.contains(&off) {
                    gathered.push(off);
                }
            }
        }
        // Daylight sorts first exactly as the seasonal candidate lattice
        // arranges — the larger east offset reading the summer side.
        gathered.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        offsets = gathered;
        seasonal = offsets.len() > 1;
        if offsets.is_empty() {
            offsets = vec![standard];
        }
    }
    let valid: Vec<f64> = offsets
        .iter()
        .copied()
        .filter(|offset| tz_offset_at(zone, local_epoch - *offset) == *offset)
        .collect();
    if valid.is_empty() {
        return None;
    }
    if valid.len() == 1 {
        return Some(valid[0]);
    }
    if seasonal && isdst > 0 {
        if zone_eras(zone).is_some() {
            // The daylight-first candidate exactly as the sorted table
            // lattice arranges — wartime double-summer offsets included.
            return Some(valid[0]);
        }
        return Some(standard + 3600.0);
    }
    if seasonal && isdst == 0 {
        if zone_eras(zone).is_some() {
            return Some(*valid.last().unwrap_or(&valid[0]));
        }
        return Some(standard);
    }
    Some(valid[0])
}

fn zone_abbrev_for_isdst(zone: &str, isdst: i64) -> String {
    if exact_scalar_zero_zone(zone) {
        return zone.to_string();
    }
    if let Some((standard, daylight)) = zone_abbrev_pair(zone) {
        if isdst == 1 && !daylight.trim().is_empty() {
            return daylight;
        }
        return standard;
    }
    zone.to_string()
}

/// GNU's tzone attribute shape: UTC and GMT themselves stay scalar, the
/// zoneinfo lattice carries c(zone, standard abbreviation, DST
/// abbreviation), and unknown names fall back to the scalar spelling.
fn tzone_attr_values(zone: &str) -> Vec<String> {
    if exact_scalar_zero_zone(zone) {
        return vec![zone.to_string()];
    }
    if let Some((standard, daylight)) = zone_abbrev_pair(zone) {
        return vec![zone.to_string(), standard, daylight];
    }
    vec![zone.to_string()]
}

pub fn broken_from_epoch(seconds: f64) -> Broken {
    if !seconds.is_finite() {
        // GNU's non-finite lattice exactly — the seconds component carries
        // the input bits verbatim so NA, NaN and the infinities survive
        // the round trip exactly as the bit lattice arranges.
        return Broken {
            sec: seconds,
            min: NA_I,
            hour: NA_I,
            mday: NA_I,
            mon: NA_I,
            year: NA_I,
            wday: NA_I,
            yday: NA_I,
            isdst: NA_I,
            gmtoff: NA_F,
            zone_override: None,
            valid: false,
            has_date: false,
        };
    }
    let days = (seconds / 86400.0).floor() as i64;
    if days.abs() > 1_000_000_000_000 {
        return Broken {
            sec: seconds,
            min: NA_I,
            hour: NA_I,
            mday: NA_I,
            mon: NA_I,
            year: NA_I,
            wday: NA_I,
            yday: NA_I,
            isdst: NA_I,
            gmtoff: NA_F,
            zone_override: None,
            valid: false,
            has_date: false,
        };
    }
    let rem = seconds - days as f64 * 86400.0;
    let (y, m, d) = r_core::civil::civil_from_days(days);
    if !((i32::MIN as i64 + 1)..=i32::MAX as i64).contains(&(y - 1900)) {
        return Broken {
            sec: seconds,
            min: NA_I,
            hour: NA_I,
            mday: NA_I,
            mon: NA_I,
            year: NA_I,
            wday: NA_I,
            yday: NA_I,
            isdst: NA_I,
            gmtoff: NA_F,
            zone_override: None,
            valid: false,
            has_date: false,
        };
    }
    let hour = (rem / 3600.0).floor() as i64;
    let min = ((rem - hour as f64 * 3600.0) / 60.0).floor() as i64;
    let sec = rem - hour as f64 * 3600.0 - min as f64 * 60.0;
    let wday = r_core::civil::weekday_of(days) as i64;
    let jan1 = r_core::civil::days_from_civil(y, 1, 1);
    Broken {
        sec,
        min,
        hour,
        mday: d as i64,
        mon: m as i64 - 1,
        year: y - 1900,
        wday,
        yday: (days - jan1),
        isdst: 0,
        gmtoff: 0.0,
        zone_override: None,
        valid: true,
        has_date: true,
    }
}

pub fn assemble(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    rows: &[Broken],
    zone_name: &str,
) -> ValueId {
    let n = rows.len();
    let mut sec: Vec<f64> = Vec::with_capacity(n);
    let mut min: Vec<i32> = Vec::with_capacity(n);
    let mut hour: Vec<i32> = Vec::with_capacity(n);
    let mut mday: Vec<i32> = Vec::with_capacity(n);
    let mut mon: Vec<i32> = Vec::with_capacity(n);
    let mut year: Vec<i32> = Vec::with_capacity(n);
    let mut wday: Vec<i32> = Vec::with_capacity(n);
    let mut yday: Vec<i32> = Vec::with_capacity(n);
    let mut isdst: Vec<i32> = Vec::with_capacity(n);
    let mut zone: Vec<r_core::intern::InternedStr> = Vec::with_capacity(n);
    // GNU's gmtoff component is integer even when empty; NA represents an
    // unstated local-time offset exactly as the strptime lattice arranges.
    let mut gmtoff: Vec<i32> = Vec::with_capacity(n);
    let na32 = r_core::object::NA_INTEGER;
    let zone_empty = interner.intern_string("");
    for row in rows {
        if !row.valid {
            // The seconds component carries the input bits exactly as the
            // non-finite lattice arranges — NA, NaN and the infinities
            // surviving the round trip verbatim; GNU sets isdst = -1L and
            // zone = "" for invalid/non-finite POSIXlt rows.
            sec.push(row.sec);
            min.push(na32);
            hour.push(na32);
            mday.push(na32);
            mon.push(na32);
            year.push(na32);
            wday.push(na32);
            yday.push(na32);
            isdst.push(-1);
            zone.push(zone_empty);
            gmtoff.push(na32);
        } else {
            sec.push(row.sec);
            min.push(row.min as i32);
            hour.push(row.hour as i32);
            mday.push(row.mday as i32);
            mon.push(row.mon as i32);
            year.push(row.year as i32);
            wday.push(if row.wday == NA_I {
                na32
            } else {
                row.wday as i32
            });
            yday.push(if row.yday == NA_I {
                na32
            } else {
                row.yday as i32
            });
            isdst.push(row.isdst as i32);
            let zone_text = row
                .zone_override
                .clone()
                .unwrap_or_else(|| zone_abbrev_for_isdst(zone_name, row.isdst));
            zone.push(interner.intern_string(&zone_text));
            gmtoff.push(if row.gmtoff.is_nan() {
                na32
            } else {
                row.gmtoff.round() as i32
            });
        }
    }
    let fields: Vec<(&str, RObject)> = vec![
        ("sec", RObject::Real(sec)),
        ("min", RObject::Integer(min)),
        ("hour", RObject::Integer(hour)),
        ("mday", RObject::Integer(mday)),
        ("mon", RObject::Integer(mon)),
        ("year", RObject::Integer(year)),
        ("wday", RObject::Integer(wday)),
        ("yday", RObject::Integer(yday)),
        ("isdst", RObject::Integer(isdst)),
        ("zone", RObject::String(zone)),
        ("gmtoff", RObject::Integer(gmtoff)),
    ];
    let mut ids = Vec::with_capacity(fields.len());
    let mut names = Vec::with_capacity(fields.len());
    for (name, obj) in fields {
        ids.push(heap.alloc(obj));
        names.push(interner.intern_string(name));
    }
    let list = heap.alloc(RObject::List(ids));
    // Attributes in GNU's order exactly: names, class, tzone, balanced.
    let names_obj = heap.alloc(RObject::String(names));
    let list =
        r_core::prim::copy_with_attrib(heap, interner, list, "names", names_obj).unwrap_or(list);
    let class_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXlt"),
        interner.intern_string("POSIXt"),
    ]));
    let list =
        r_core::prim::copy_with_attrib(heap, interner, list, "class", class_obj).unwrap_or(list);
    let tzone_values = tzone_attr_values(zone_name);
    let tzone_ids: Vec<_> = tzone_values
        .iter()
        .map(|value| interner.intern_string(value))
        .collect();
    let tzone_obj = heap.alloc(RObject::String(tzone_ids));
    let list =
        r_core::prim::copy_with_attrib(heap, interner, list, "tzone", tzone_obj).unwrap_or(list);
    let balanced_obj = heap.alloc(RObject::Logical(vec![1]));
    r_core::prim::copy_with_attrib(heap, interner, list, "balanced", balanced_obj).unwrap_or(list)
}

/// Whether a format contains the input-side %Z directive. GNU rejects that
/// directive outright; an escaped %%Z is only literal text and does not.
pub fn format_uses_input_zone_name(format: &str) -> bool {
    let bytes = format.as_bytes();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b'%' {
            if bytes[i + 1] == b'%' {
                i += 2;
                continue;
            }
            if bytes[i + 1] == b'Z' {
                return true;
            }
            i += 1;
        }
        i += 1;
    }
    false
}

/// Parse a vector of inputs exactly as the primitive arranges — format
/// recycled across rows, unparseable rows NA.
pub fn strptime_rows(inputs: &[String], formats: &[String], zone: &str) -> Vec<Broken> {
    strptime_rows_collect(inputs, formats, zone, &mut Vec::new())
}

/// The collecting variant exactly as the primitive arranges — scan-time
/// warnings surfacing one per offending row exactly as GNU's per-row
/// strptime_internal warning lattice arranges.
pub fn strptime_rows_collect(
    inputs: &[String],
    formats: &[String],
    zone: &str,
    warnings: &mut Vec<String>,
) -> Vec<Broken> {
    let now = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or_default();
    let today = ((now + tz_offset_at(zone, now)) / 86400.).floor() as i64;
    inputs
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let fmt = &formats[i % formats.len()];
            match scan(text, fmt) {
                Some(raw) => reconcile(&raw, today, warnings, zone),
                None => reconcile(&Raw::default(), today, warnings, zone),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_only_uses_civil_day() {
        let raw = scan("13:45:30", "%H:%M:%S").expect("clock scan");
        for (y, m, d) in [(2024, 12, 31), (2025, 1, 1)] {
            let today = r_core::civil::days_from_civil(y, m, d);
            let broken = reconcile(&raw, today, &mut Vec::new(), "UTC");
            assert!(broken.valid);
            assert_eq!(broken.year, y - 1900);
            assert_eq!(broken.mon, m as i64 - 1);
            assert_eq!(broken.mday, d as i64);
            assert_eq!(broken.hour, 13);
        }
    }

    #[test]
    fn strptime_carries_gnus_zone_abbreviation_lattice() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let inputs = vec![
            "2024-01-15 12:00:00".to_string(),
            "2024-07-15 12:00:00".to_string(),
        ];
        let formats = vec!["%Y-%m-%d %H:%M:%S".to_string()];
        let rows = strptime_rows(&inputs, &formats, "America/New_York");
        let lt = assemble(&mut heap, &mut interner, &rows, "America/New_York");
        let Some(RObject::List(fields)) = heap.object(lt) else {
            panic!("POSIXlt assembles as a list");
        };
        let texts = |idx: usize| -> Vec<String> {
            match heap.object(fields[idx]) {
                Some(RObject::String(vals)) => vals
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect(),
                _ => panic!("zone component is character"),
            }
        };
        assert_eq!(texts(9), vec!["EST".to_string(), "EDT".to_string()]);
        let Some(RObject::Integer(isdst)) = heap.object(fields[8]) else {
            panic!("isdst component is integer");
        };
        assert_eq!(isdst.as_slice(), &[0, 1]);
        let Some(RObject::Integer(gmtoff)) = heap.object(fields[10]) else {
            panic!("gmtoff component is integer");
        };
        assert_eq!(gmtoff.as_slice(), &[r_core::object::NA_INTEGER; 2]);
        let tzone = r_core::attrib::get_attrib(&heap, &interner, lt, "tzone").expect("tzone");
        let Some(RObject::String(tzones)) = heap.object(tzone) else {
            panic!("tzone is character");
        };
        let tzones: Vec<String> = tzones
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect();
        assert_eq!(
            tzones,
            vec![
                "America/New_York".to_string(),
                "EST".to_string(),
                "EDT".to_string()
            ]
        );
        let balanced = r_core::attrib::get_attrib(&heap, &interner, lt, "balanced");
        assert!(
            matches!(balanced, Some(id) if matches!(heap.object(id), Some(RObject::Logical(v)) if v == &vec![1]))
        );
    }

    #[test]
    fn percent_z_reconverts_into_the_target_zone() {
        let raw = scan("2024-01-15 12:00:00 +0200", "%Y-%m-%d %H:%M:%S %z").expect("%z scan");
        let row = reconcile(&raw, 0, &mut Vec::new(), "America/New_York");
        assert_eq!((row.hour, row.min), (5, 0));
        assert_eq!(row.gmtoff, 7200.0);
        assert_eq!(row.zone_override.as_deref(), Some(""));
        let utc = reconcile(&raw, 0, &mut Vec::new(), "UTC");
        assert_eq!((utc.hour, utc.min), (10, 0));
        assert_eq!(utc.gmtoff, 0.0);
        assert_eq!(utc.zone_override.as_deref(), Some("UTC"));
    }
}
