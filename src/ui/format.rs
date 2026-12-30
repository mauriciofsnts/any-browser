//! Sizes, numbers, dates and durations as text.

use crate::i18n::{Lang, lang};

pub fn fmt_size(n: u64) -> String {
    // Finder uses decimal units (1 KB = 1000 bytes).
    if n < 1000 {
        return if n == 1 { "1 byte".into() } else { format!("{n} bytes") };
    }
    let units = ["KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64 / 1000.0;
    let mut u = 0;
    while v >= 1000.0 && u < units.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    let s = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {}", s.replace('.', tr!(".", ",")), units[u])
}

pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push_str(tr!(",", "."));
        }
        out.push(c);
    }
    out
}

pub fn fmt_eta(secs: f64) -> String {
    let s = secs.round() as u64;
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min", s.div_ceil(60))
    } else {
        format!("{} h {} min", s / 3600, (s % 3600) / 60)
    }
}

/// "Today 14:02", "Yesterday 09:10", or "Mar 12, 2025 18:40", like Finder.
pub fn fmt_date(d: chrono::DateTime<chrono::Utc>) -> String {
    let local = d.with_timezone(&chrono::Local);
    let today = chrono::Local::now().date_naive();
    let date = local.date_naive();
    let time = local.format("%H:%M");
    if date == today {
        trf!("Today {time}", "Hoje {time}")
    } else if Some(date) == today.pred_opt() {
        trf!("Yesterday {time}", "Ontem {time}")
    } else {
        fmt_day(date, &time.to_string())
    }
}

fn fmt_day(date: chrono::NaiveDate, time: &str) -> String {
    use chrono::Datelike;
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const PT: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
    let (day, month, year) = (date.day(), date.month0() as usize, date.year());
    match lang() {
        Lang::En => format!("{} {day}, {year} {time}", EN[month]),
        Lang::Pt => format!("{day} de {} de {year} {time}", PT[month]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_like_finder() {
        assert_eq!(fmt_size(0), "0 bytes");
        assert_eq!(fmt_size(999), "999 bytes");
        assert_eq!(fmt_size(1500), "1.5 KB");
        assert_eq!(fmt_size(20_971_643), "21 MB");
    }

    #[test]
    fn follows_the_language() {
        let date = chrono::NaiveDate::from_ymd_opt(2025, 3, 12).unwrap();
        assert_eq!(group_digits(1_234_567), "1,234,567");
        assert_eq!(fmt_day(date, "18:40"), "Mar 12, 2025 18:40");
        crate::i18n::set_lang(Lang::Pt);
        assert_eq!(fmt_size(1500), "1,5 KB");
        assert_eq!(group_digits(1_234_567), "1.234.567");
        assert_eq!(fmt_day(date, "18:40"), "12 de mar. de 2025 18:40");
    }
}
