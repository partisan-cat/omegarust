// SPDX-License-Identifier: GPL-3.0-or-later
//! Dates in a sheet: Excel has them as days since 1900, others as a text in some order.

/// Days from 1970-01-01 of a day of the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let day = of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Excel's day 0 is 1899-12-30.
const EXCEL: i64 = 25_569;

/// A number that Excel would show as a date between 1990 and 2100.
fn serial(value: &str) -> Option<i64> {
    let whole = value.trim().split('.').next()?;
    let n: i64 = whole.parse().ok()?;
    let rest = &value.trim()[whole.len()..];
    let digits = rest.chars().skip(1).all(|c| c.is_ascii_digit());
    ((32_874..73_051).contains(&n) && digits).then_some(n)
}

/// What a cell of dates has, as a person reads it: `46383` is `2026-12-27`, and a text stays as it is.
#[must_use]
pub fn date_of(value: &str) -> String {
    match serial(value) {
        Some(n) => {
            let (y, m, d) = civil(n - EXCEL);
            format!("{y:04}-{m:02}-{d:02}")
        }
        None => value.trim().to_owned(),
    }
}

/// Whether a text is a day like `2026-12-27`.
#[must_use]
pub fn is_date(value: &str) -> bool {
    parts(value).is_some()
}

fn parts(day: &str) -> Option<(i64, i64, i64)> {
    let mut all = day.trim().splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (all.next()??, all.next()??, all.next()??);
    ((1..=12).contains(&m) && (1..=31).contains(&d) && y > 1000).then_some((y, m, d))
}

/// A day, `2026-12-27`, written like the ones that a column has already; and whether that is a number.
pub(super) fn written_like(day: &str, there: &[&str]) -> (String, bool) {
    let Some((y, m, d)) = parts(day) else {
        return (day.to_owned(), false);
    };
    let there: Vec<&str> = there
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .collect();
    let Some(last) = there.last() else {
        return (day.to_owned(), false);
    };
    if serial(last).is_some() {
        return ((days(y, m, d) + EXCEL).to_string(), true);
    }
    let Some(sign) = last.chars().find(|c| matches!(c, '/' | '.' | '-')) else {
        return (day.to_owned(), false);
    };
    let read = |t: &str| -> Option<Vec<(i64, usize)>> {
        let all = t
            .split(sign)
            .map(|p| Some((p.trim().parse().ok()?, p.trim().len())));
        let all: Vec<(i64, usize)> = all.collect::<Option<_>>()?;
        (all.len() == 3).then_some(all)
    };
    let all: Vec<Vec<(i64, usize)>> = there.iter().filter_map(|t| read(t)).collect();
    let Some(like) = all.last() else {
        return (day.to_owned(), false);
    };
    let over = |i: usize| all.iter().any(|p| p[i].0 > 12);
    // which part is the year, the month and the day
    let order = if like[0].1 == 4 {
        [y, m, d]
    } else if over(1) && !over(0) {
        [m, d, y]
    } else {
        [d, m, y]
    };
    let two = all
        .iter()
        .any(|p| p.iter().any(|(n, len)| *n < 10 && *len == 2));
    let one = all
        .iter()
        .any(|p| p.iter().any(|(n, len)| *n < 10 && *len == 1));
    let out = order.iter().zip(like).map(|(n, (_, len))| {
        if *n == y && *len == 2 {
            format!("{:02}", y % 100)
        } else if *n == y || one && !two {
            n.to_string()
        } else {
            format!("{n:02}")
        }
    });
    (out.collect::<Vec<_>>().join(&sign.to_string()), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_of_excel() {
        assert_eq!(date_of("46383"), "2026-12-27");
        assert_eq!(date_of("46383.5"), "2026-12-27");
        assert_eq!(date_of("45351"), "2024-02-29");
        assert_eq!(date_of("12"), "12");
        assert_eq!(date_of(" 27/12/2026 "), "27/12/2026");
        assert_eq!(days(1970, 1, 1), 0);
        for n in (32_874..73_050).step_by(13) {
            let (y, m, d) = civil(n - EXCEL);
            assert_eq!(days(y, m, d) + EXCEL, n);
        }
    }

    #[test]
    fn like_the_others() {
        let like = |there: &[&str]| written_like("2026-02-07", there).0;
        assert_eq!(like(&[]), "2026-02-07");
        assert_eq!(like(&["2025-01-30"]), "2026-02-07");
        assert_eq!(like(&["30/01/2025", "02/01/2026"]), "07/02/2026");
        assert_eq!(like(&["1/30/2025", "1/2/2026"]), "2/7/2026");
        assert_eq!(like(&["30.1.25"]), "7.2.26");
        assert_eq!(like(&["yesterday"]), "2026-02-07");
        assert_eq!(
            written_like("2026-12-27", &["46380"]),
            ("46383".to_owned(), true)
        );
    }
}
