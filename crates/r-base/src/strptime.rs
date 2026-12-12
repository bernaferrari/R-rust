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
fn scan(input: &str, format: &str, warnings: &mut Vec<String>) -> Option<Raw> {
    if input == "\0NA" {
        return None;
    }
    let mut raw = Raw::default();
    scan_fields(input.as_bytes(), format.as_bytes(), 0, &mut raw, warnings)?;
    Some(raw)
}

fn scan_fields(
    inp: &[u8],
    fmt: &[u8],
    mut ip: usize,
    raw: &mut Raw,
    warnings: &mut Vec<String>,
) -> Option<usize> {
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
                scan_os_sec(inp, &mut ip, raw);
                continue;
            }
            let d = fmt[fp];
            fp += 1;
            if matches!(d, b'Y' | b'y' | b'm' | b'd' | b'e') {
                while inp.get(ip) == Some(&b' ') {
                    ip += 1;
                }
            }
            match d {
                // Rstrptime.h expands %F as a fixed subformat, leaving
                // the input cursor ready for any following directives.
                b'F' => ip = scan_fields(inp, b"%Y-%m-%d", ip, raw, warnings)?,

                b'%' => {
                    if ip >= inp.len() || inp[ip] != b'%' {
                        return None;
                    }
                    ip += 1;
                }
                b'Y' => {
                    // Rstrptime.h reads at most four year digits, including
                    // in separator-free dates such as %Y%m%d.
                    let (v, n) = read_int(inp, ip, 4)?;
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
                    let (v, n) = read_int(inp, ip, 2)?;
                    raw.mday = Some(v);
                    ip += n;
                }
                // The C locale clock and the ISO time directive both
                // consume H:M:S, permitting single-digit components.
                b'X' | b'T' => {
                    let (hour, n) = read_int(inp, ip, 2)?;
                    ip += n;
                    if inp.get(ip) != Some(&b':') {
                        return None;
                    }
                    let (minute, n) = read_int(inp, ip + 1, 2)?;
                    ip += n + 1;
                    if inp.get(ip) != Some(&b':') {
                        return None;
                    }
                    ip += 1;
                    raw.hour = Some(hour);
                    raw.min = Some(minute);
                    scan_sec(inp, &mut ip, raw, None)?;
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
                    scan_sec(inp, &mut ip, raw, None)?;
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
                    // GNU Rstrptime.h accepts only signed RFC 822 offsets.
                    while inp.get(ip) == Some(&b' ') {
                        ip += 1;
                    }
                    let sign = match inp.get(ip)? {
                        b'+' => 1,
                        b'-' => -1,
                        _ => return None,
                    };
                    let (hhmm, digits) = read_int(inp, ip + 1, 4)?;
                    if digits != 4 || hhmm % 100 >= 60 {
                        return None;
                    }
                    if hhmm > 1400 {
                        warnings.push("values for %z outside +/-1400 are an error".to_string());
                        return None;
                    }
                    // R truncates minutes to hundredths of an hour before
                    // converting to seconds. For example, +0001 means 36s.
                    let hundredths = (hhmm / 100) * 100 + (hhmm % 100) * 50 / 30;
                    raw.gmtoff = Some(sign * hundredths * 36);
                    ip += 5;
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
    Some(ip)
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

fn invalid_row() -> Broken {
    Broken {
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
    }
}

/// Reconcile one row exactly as GNU's post-scan logic arranges: range
/// validation, %j filling, week reconciliation, weekday/day-of-year
/// derivation, and the zone-offset conversion.
fn reconcile(raw: &Raw, today: i64, warnings: &mut Vec<String>, zone: &str) -> Broken {
    let mut invalid = invalid_row();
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
    // %j can specify a calendar date without %Y. Use the current
    // year in the requested zone, just as for a clock-only parse.
    let year = raw
        .year
        .or_else(|| raw.yday.map(|_| r_core::civil::civil_from_days(today).0));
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
        && !(0..=24).contains(&h)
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

    // Rstrptime.h fills missing calendar fields during the scan if
    // month, day or year requested weekday computation. Otherwise
    // datetime.c::glibc_fix resolves the ordinal after filling the year.
    if let (Some(y), Some(j)) = (year, raw.yday) {
        if !(1..=366).contains(&j) {
            return invalid;
        }
        if mon.is_none() || mday.is_none() {
            let during_scan =
                raw.wday.is_none() && (raw.year.is_some() || mon.is_some() || mday.is_some());
            let calendar = if during_scan {
                // The scanner's unfilled tm_year is NA_INTEGER. Its
                // Gregorian calendar has a leap day.
                raw.year
                    .unwrap_or(i64::from(r_core::object::NA_INTEGER) + 1900)
            } else {
                y
            };
            if j > days_in_year(calendar) {
                if !during_scan {
                    return invalid;
                }
                warnings.push(format!("day-of-year {j} in year {calendar} is invalid"));
                mon.get_or_insert(12);
                mday.get_or_insert(32);
            } else {
                let days = r_core::civil::days_from_civil(calendar, 1, 1) + j - 1;
                let (_, m, d) = r_core::civil::civil_from_days(days);
                if !during_scan || mon.is_none() {
                    mon = Some(i64::from(m));
                }
                if !during_scan || mday.is_none() {
                    mday = Some(i64::from(d));
                }
            }
        }
    }

    // Rstrptime.h computes the week before glibc_fix fills the year.
    // With no year day_of_the_week leaves the supplied weekday intact.
    if let Some(week) = raw.week_u.or(raw.week_w) {
        if !(0..=53).contains(&week) {
            return invalid;
        }
        if let Some(wd) = raw.wday
            && raw.yday.is_none()
            && (mon.is_none() || mday.is_none())
        {
            let calendar = raw
                .year
                .unwrap_or(i64::from(r_core::object::NA_INTEGER) + 1900);
            let jan1 = r_core::civil::days_from_civil(calendar, 1, 1);
            let first = if raw.year.is_some() {
                r_core::civil::weekday_of(jan1) as i64
            } else {
                wd
            };
            let offset = i64::from(raw.week_u.is_none());
            let mut ordinal = (7 - first + offset) % 7 + (week - 1) * 7 + wd - offset;
            if ordinal < 0 {
                ordinal += 7;
            }
            if ordinal < 0 {
                return invalid;
            }
            if ordinal >= days_in_year(calendar) {
                warnings.push(format!(
                    "(0-based) yday {ordinal} in year {calendar} is invalid"
                ));
                return invalid;
            }
            let (_, m, d) = r_core::civil::civil_from_days(jan1 + ordinal);
            mon.get_or_insert(i64::from(m));
            mday.get_or_insert(i64::from(d));
        }
    }

    // datetime.c::glibc_fix applies only after a successful scan. A
    // month on its own is ambiguous, but a day can borrow today's month.
    if mon.is_some() && mday.is_none() {
        return invalid;
    }
    let (year, mon, mday) = match (year, mon, mday) {
        (Some(y), Some(m), Some(d)) => (y, m as u32, d as u32),
        _ => {
            let (y, m, d) = r_core::civil::civil_from_days(today);
            (
                year.unwrap_or(y),
                mon.map_or(m, |v| v as u32),
                mday.map_or(d, |v| v as u32),
            )
        }
    };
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

    // validate_tm treats 24:00:00 specially, before calendar validation.
    // The fractional part of %OS is reapplied separately by makelt.
    let midnight = hour == 24;
    let days = r_core::civil::days_from_civil(year, mon, mday);
    let (year, mon, mday, days) = if midnight {
        if min != 0 || sec.trunc() != 0.0 {
            return invalid;
        }
        hour = 0;
        let next_month = if mon == 12 {
            r_core::civil::days_from_civil(year + 1, 1, 1)
        } else {
            r_core::civil::days_from_civil(year, mon + 1, 1)
        };
        let tomorrow = (days + 1).min(next_month);
        let (y, m, d) = r_core::civil::civil_from_days(tomorrow);
        (y, m, d, tomorrow)
    } else {
        if r_core::civil::civil_from_days(days) != (year, mon, mday) {
            return invalid;
        }
        (year, mon, mday, days)
    };

    let mut out = Broken {
        sec,
        min,
        hour,
        mday: i64::from(mday),
        mon: i64::from(mon) - 1,
        year: year - 1900,
        wday: r_core::civil::weekday_of(days) as i64,
        yday: days - r_core::civil::days_from_civil(year, 1, 1),
        isdst: 0,
        gmtoff: 0.0,
        zone_override: None,
        valid: true,
        has_date: true,
    };

    // %z conversion exactly as GNU arranges: the parsed time reads as local
    // at the parsed offset, the instant then re-derived in the target zone —
    // shifting the clock and potentially the date. A parsed %z survives as
    // the element's integer gmtoff, while a non-UTC target leaves the zone
    // component empty exactly as GNU's strptime lattice arranges.
    if let Some(off) = raw.gmtoff {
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
    } else if midnight || sec >= 60.0 {
        // do_strptime keeps the parsed second, borrowing wday and yday
        // from a normalized copy. The glibc build uses timegm00 for UTC,
        // which computes them from the civil date without carrying seconds.
        let utc = exact_scalar_zero_zone(zone);
        if !utc {
            // The normalized clock differs, so no DST hint or zone name
            // is transferred back to the parsed fields (PR#18581).
            out.isdst = -1;
            out.gmtoff = NA_F;
            out.zone_override = Some(String::new());
        }
        if hour == 23 && min == 59 && sec >= 60.0 && !(GLIBC_TIME && utc) {
            let tomorrow = days + 1;
            let y = r_core::civil::civil_from_days(tomorrow).0;
            out.wday = r_core::civil::weekday_of(tomorrow) as i64;
            out.yday = tomorrow - r_core::civil::days_from_civil(y, 1, 1);
        }
    } else {
        // Without %z GNU leaves gmtoff unknown for the zoneinfo lattice —
        // even though the seasonal isdst flag and zone abbreviation are
        // known — while the exact UTC/GMT spellings carry their zero offset.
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
    heap.io.environment_value("TZ").unwrap_or_default()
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

struct TzEra {
    start: i64,
    offset: i32,
    abbrev: &'static str,
    isdst: bool,
}

#[path = "tztables.rs"]
mod tables;

fn zone_table(zone: &str) -> Option<&'static (&'static [TzEra], Tail)> {
    let index = tables::NAMES
        .binary_search_by_key(&zone, |&(name, _)| name)
        .ok()?;
    tables::TABLES.get(tables::NAMES[index].1)
}

fn zone_eras(zone: &str) -> Option<&'static [TzEra]> {
    zone_table(zone).map(|row| row.0)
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
#[derive(Clone, Copy)]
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

pub(crate) const GLIBC_TIME: bool = cfg!(all(target_os = "linux", target_env = "gnu"));

// All targets use the same pinned TZif data. Negative DST rules keep
// the standard/daylight assignments in the footer, including Dublin's
// standard summer time and winter GMT.
fn zone_tail(zone: &str) -> Option<Tail> {
    zone_table(zone).map(|row| row.1)
}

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

/// Use the initial era before the first transition and the POSIX rule
/// after the last recorded transition.
fn table_era_at(zone: &str, epoch: f64) -> Option<(i32, &'static str, bool)> {
    let (eras, tail) = zone_table(zone)?;
    Some(era_at(eras, *tail, epoch))
}

fn era_at(eras: &[TzEra], tail: Tail, epoch: f64) -> (i32, &'static str, bool) {
    if !epoch.is_finite() {
        let first = &eras[0];
        return (first.offset, first.abbrev, first.isdst);
    }
    let last = eras.last().expect("zone eras never empty");
    if epoch >= last.start as f64 {
        return tail_era_at(&tail, epoch);
    }
    let key = epoch.floor() as i64;
    let end = eras.partition_point(|era| era.start <= key);
    let era = &eras[end.saturating_sub(1)];
    (era.offset, era.abbrev, era.isdst)
}

pub(crate) fn zone_abbrev_at(zone: &str, epoch: f64) -> Option<String> {
    table_era_at(zone, epoch).map(|(_, abbrev, _)| abbrev.to_owned())
}

pub(crate) fn has_zone(zone: &str) -> bool {
    zone_table(zone).is_some()
}

pub(crate) fn portable_zone_names() -> impl Iterator<Item = &'static str> {
    tables::NAMES.iter().map(|&(name, _)| name)
}

pub fn tz_offset_at(zone: &str, epoch: f64) -> f64 {
    table_era_at(zone, epoch).map_or_else(
        || tz_offset_seconds(zone),
        |(offset, _, _)| f64::from(offset),
    )
}

// After a failed TZif lookup, R's bundled tzcode tries a POSIX TZ
// specification, then falls back to GMT. Cover its fixed-offset form
// here. A trailing DST name or transition rule is not a fixed offset.
fn fixed_posix_zone(zone: &str) -> Option<(&str, i32)> {
    if zone.starts_with(':') {
        return None;
    }
    let (name, offset) = if let Some(quoted) = zone.strip_prefix('<') {
        quoted.split_once('>')?
    } else {
        let end = zone.find(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | ','))?;
        zone.split_at(end)
    };
    if name.len() > 100 {
        return None;
    }
    // POSIX specifies the seconds to add to local time to obtain UTC.
    let (sign, digits) = match offset.as_bytes().first()? {
        b'-' => (1, &offset[1..]),
        b'+' => (-1, &offset[1..]),
        _ => (-1, offset),
    };
    let number = |text: &str, max: i32| {
        if !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse::<i32>().ok().filter(|&n| n <= max)
    };
    let mut parts = digits.split(':');
    let hours = number(parts.next()?, 167)?;
    let minutes = number(parts.next().unwrap_or("0"), 59)?;
    let seconds = number(parts.next().unwrap_or("0"), 60)?;
    if parts.next().is_some() {
        return None;
    }
    Some((name, sign * (hours * 3600 + minutes * 60 + seconds)))
}

pub fn tz_offset_seconds(zone: &str) -> f64 {
    if !GLIBC_TIME && !has_zone(zone) {
        return fixed_posix_zone(zone).map_or(0.0, |(_, offset)| f64::from(offset));
    }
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
    if !GLIBC_TIME {
        // localtime.c::settzname scrubs bytes outside TZ_ABBR_CHAR_SET
        // and limits the visible abbreviation to TZ_ABBR_MAX_LEN bytes.
        let name = fixed_posix_zone(zone).map_or("GMT", |(name, _)| name);
        let standard = name
            .bytes()
            .take(16)
            .map(|b| {
                if b.is_ascii_alphanumeric() || b" :+-._".contains(&b) {
                    char::from(b)
                } else {
                    '_'
                }
            })
            .collect();
        return Some((standard, "   ".to_string()));
    }
    None
}

fn standard_offset(zone: &str) -> f64 {
    if let Some(tail) = zone_tail(zone) {
        match tail {
            Tail::Seasonal { std, .. } => std as f64,
            Tail::Fixed { off, .. } => off as f64,
        }
    } else {
        tz_offset_seconds(zone)
    }
}

pub(crate) fn zone_isdst_at(zone: &str, epoch: f64) -> bool {
    matches!(table_era_at(zone, epoch), Some((_, _, true)))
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

// glibc time/mktime.c searches both sides of a mismatched tm_isdst
// for the requested season. Its stride and bound cover historical short
// seasons and multi-year changes. Use the recorded offset, including
// half-hour changes, before falling back to a one-hour adjustment.
fn glibc_offset_for_hint(zone: &str, instant: f64, offset: f64, isdst: i64) -> f64 {
    if isdst < 0 || exact_scalar_zero_zone(zone) {
        return offset;
    }
    let Some(&(eras, tail)) = zone_table(zone) else {
        return offset;
    };
    let daylight = isdst > 0;
    if era_at(eras, tail, instant).2 == daylight {
        return offset;
    }
    const STRIDE: i32 = 601_200;
    const LIMIT: i32 = 457_243_209 / 2 + STRIDE;
    let fixed = matches!(tail, Tail::Fixed { .. })
        && instant - f64::from(LIMIT) >= eras[eras.len() - 1].start as f64;
    if !fixed {
        for delta in (STRIDE..LIMIT).step_by(STRIDE as usize) {
            for shift in [-delta, delta] {
                let (other, _, flag) = era_at(eras, tail, instant + f64::from(shift));
                if flag == daylight {
                    return f64::from(other);
                }
            }
        }
    }
    offset + if daylight { 3600.0 } else { -3600.0 }
}

/// Resolve a local civil time. A repeated hour has two candidates, a
/// missing hour none. For a unique candidate the portable tzcode oracle
/// accepts the observed offset even when the supplied DST flag is stale.
pub(crate) fn tz_offset_for_local_isdst(zone: &str, local_epoch: f64, isdst: i64) -> Option<f64> {
    if !local_epoch.is_finite() {
        return Some(tz_offset_at(zone, local_epoch));
    }
    let standard = standard_offset(zone);
    if zone_eras(zone).is_none() {
        return Some(standard);
    }
    let offsets = {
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
        gathered
    };
    let valid: Vec<f64> = offsets
        .iter()
        .copied()
        .filter(|offset| tz_offset_at(zone, local_epoch - *offset) == *offset)
        .collect();
    if valid.is_empty() {
        return None;
    }
    if let [offset] = valid.as_slice() {
        return Some(if GLIBC_TIME {
            glibc_offset_for_hint(zone, local_epoch - offset, *offset, isdst)
        } else {
            *offset
        });
    }
    if isdst >= 0
        && let Some(&matched) = valid
            .iter()
            .find(|&&offset| zone_isdst_at(zone, local_epoch - offset) == (isdst > 0))
    {
        return Some(matched);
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
/// abbreviation). Bundled tzcode also supplies this pair for unknown zones.
fn tzone_attr_values(zone: &str) -> Vec<String> {
    if exact_scalar_zero_zone(zone) {
        return vec![zone.to_string()];
    }
    if let Some((standard, daylight)) = zone_abbrev_pair(zone) {
        return vec![zone.to_string(), standard, daylight];
    }
    vec![zone.to_string()]
}

/// POSIXct instants carry the offset of their own era. An invalid
/// instant has no era. Only GNU's UTC and GMT conversions unconditionally
/// fill the zone and offset, even for NA, NaN and infinite seconds.
pub(crate) fn local_from_epoch(seconds: f64, zone: &str) -> Broken {
    if exact_scalar_zero_zone(zone) {
        return Broken {
            gmtoff: 0.0,
            zone_override: Some(zone.to_owned()),
            ..broken_from_epoch(seconds)
        };
    }
    if !seconds.is_finite() {
        return broken_from_epoch(seconds);
    }
    let offset = tz_offset_at(zone, seconds);
    let mut row = broken_from_epoch(seconds + offset);
    if row.valid {
        row.gmtoff = offset;
        row.isdst = i64::from(zone_isdst_at(zone, seconds));
        row.zone_override = zone_abbrev_at(zone, seconds);
    }
    row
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
    if days.unsigned_abs() > 1_000_000_000_000 {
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
            // an empty zone unless Date conversion supplies a zone.
            sec.push(row.sec);
            min.push(na32);
            hour.push(na32);
            mday.push(na32);
            mon.push(na32);
            year.push(na32);
            wday.push(na32);
            yday.push(na32);
            isdst.push(-1);
            zone.push(
                row.zone_override
                    .as_deref()
                    .map_or(zone_empty, |name| interner.intern_string(name)),
            );
            gmtoff.push(if row.gmtoff.is_finite() {
                row.gmtoff as i32
            } else {
                na32
            });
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
    // GNU do_strptime recycles both operands. An empty input stays
    // empty even when several formats are supplied.
    if inputs.is_empty() || formats.is_empty() {
        return Vec::new();
    }
    (0..inputs.len().max(formats.len()))
        .map(|i| {
            let text = &inputs[i % inputs.len()];
            let fmt = &formats[i % formats.len()];
            let row = match scan(text, fmt, warnings) {
                Some(raw) => reconcile(&raw, today, warnings, zone),
                None => invalid_row(),
            };
            // do_strptime fills the zone and offset even on invalid
            // input for exact UTC/GMT. Other zones have no local era.
            if !row.valid && exact_scalar_zero_zone(zone) {
                local_from_epoch(row.sec, zone)
            } else {
                row
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_posixlt_daylight_hints_follow_the_oracle_time_backend() {
        // The 2000 and 2001 civil midnights and 2022 relabelings are
        // from the pinned upstream datetime3.R Linux run.
        for (zone, date, hint, observed, requested) in [
            ("Pacific/Auckland", (2000, 2, 29), 0, 46_800, 43_200),
            ("Europe/Dublin", (2000, 2, 29), 0, 0, 3_600),
            ("Europe/Dublin", (2001, 4, 1), 0, 3_600, 3_600),
            ("Europe/Vienna", (2001, 4, 1), 0, 7_200, 3_600),
            ("Europe/Kyiv", (2001, 4, 1), 0, 10_800, 7_200),
            ("Europe/Moscow", (2001, 4, 1), 0, 14_400, 10_800),
            ("Australia/Melbourne", (2022, 10, 20), 0, 39_600, 36_000),
            ("UCT", (2022, 10, 20), 1, 0, 3_600),
            ("UTC", (2022, 10, 20), 1, 0, 0),
            ("GMT", (2022, 10, 20), 1, 0, 0),
            ("Australia/Lord_Howe", (2026, 1, 1), 0, 39_600, 37_800),
            ("Australia/Lord_Howe", (2026, 7, 1), 1, 37_800, 39_600),
        ] {
            let local = (r_core::civil::days_from_civil(date.0, date.1, date.2) * 86_400) as f64;
            let observed = f64::from(observed);
            let requested = f64::from(requested);
            assert_eq!(
                tz_offset_for_local_isdst(zone, local, -1),
                Some(observed),
                "{zone}"
            );
            assert_eq!(
                glibc_offset_for_hint(zone, local - observed, observed, hint),
                requested,
                "{zone}"
            );
            assert_eq!(
                tz_offset_for_local_isdst(zone, local, hint),
                Some(if GLIBC_TIME { requested } else { observed }),
                "{zone}"
            );
            let current_hint = i64::from(zone_isdst_at(zone, local - observed));
            assert_eq!(
                tz_offset_for_local_isdst(zone, local, current_hint),
                Some(observed),
                "{zone}"
            );
        }
    }

    #[test]
    fn partial_dates_use_the_civil_day_and_revalidate_the_calendar() {
        let parse = |text: &str, fmt: &str, today: i64| {
            let raw = scan(text, fmt, &mut Vec::new()).unwrap();
            reconcile(&raw, today, &mut Vec::new(), "GMT")
        };
        let leap = r_core::civil::days_from_civil(2024, 2, 29);
        let jan = r_core::civil::days_from_civil(2025, 1, 31);
        for (text, fmt, today, expected) in [
            ("2001", "%Y", jan, (101, 0, 31)),
            ("04", "%y", leap, (104, 1, 29)),
            ("03", "%d", leap, (124, 1, 3)),
            ("12-31", "%m-%d", leap, (124, 11, 31)),
            ("02 1", "%U %w", jan, (125, 0, 15)),
            ("Saturday", "%A", jan, (125, 0, 31)),
            ("%F", "%%F", leap, (124, 1, 29)),
            ("", "", leap, (124, 1, 29)),
        ] {
            let row = parse(text, fmt, today);
            assert!(row.valid && row.has_date);
            assert_eq!((row.year, row.mon, row.mday), expected, "{fmt}");
        }
        for (text, fmt) in [
            ("2001", "%Y"),
            ("31", "%d"),
            ("01", "%m"),
            ("2024-01", "%Y-%m"),
        ] {
            assert!(!parse(text, fmt, leap).valid, "{fmt}");
        }
        let missing = strptime_rows(
            &["bad".into(), "\0NA".into()],
            &["%Y".into(), "".into()],
            "GMT",
        );
        assert!(missing.iter().all(|row| !row.valid));
    }

    #[test]
    fn iso_date_retains_following_time_and_seasonal_abbreviation() {
        for fmt in ["%F %T", "%Y-%m-%d %T"] {
            let rows = strptime_rows(
                &["2024- 7- 2 04:05:06".into()],
                &[fmt.into()],
                "America/New_York",
            );
            let row = &rows[0];
            assert!(row.valid);
            assert_eq!((row.year, row.mon, row.mday), (124, 6, 2));
            assert_eq!((row.hour, row.min, row.sec), (4, 5, 6.0));
            assert_eq!(row.zone_override.as_deref(), Some("EDT"));
        }
    }

    #[test]
    fn clock_only_uses_civil_day() {
        let raw = scan("13:45:30", "%H:%M:%S", &mut Vec::new()).expect("clock scan");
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
        let raw = scan(
            "2024-01-15 12:00:00 +0200",
            "%Y-%m-%d %H:%M:%S %z",
            &mut Vec::new(),
        )
        .expect("%z scan");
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
