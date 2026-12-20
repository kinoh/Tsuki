//! Grafana の時刻表記（`now-6d/d`、RFC 3339、`2026-12-20` など）を、時間帯を踏まえた時刻へ直す。

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Datelike, Duration, Months, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

#[derive(Debug, Clone, Copy)]
pub struct TimeRange {
    pub from: DateTime<Tz>,
    pub to: DateTime<Tz>,
    pub now: DateTime<Utc>,
    /// 今を基準にした期間か
    pub relative: bool,
}

impl TimeRange {
    pub fn parse(from: &str, to: &str, now: DateTime<Utc>, tz: Tz) -> Result<Self> {
        let range = Self {
            from: parse_time(from, now, tz, false).with_context(|| format!("from: {from}"))?,
            to: parse_time(to, now, tz, true).with_context(|| format!("to: {to}"))?,
            now,
            relative: from.trim().starts_with("now") && to.trim().starts_with("now"),
        };
        if range.from >= range.to {
            bail!("from ({from}) は to ({to}) より前にする");
        }
        Ok(range)
    }

    pub fn millis(&self) -> i64 {
        (self.to - self.from).num_milliseconds()
    }
}

/// round_up は期間の終わり。日付や `/d` を、その単位の終わりへ広げる
fn parse_time(text: &str, now: DateTime<Utc>, tz: Tz, round_up: bool) -> Result<DateTime<Tz>> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("now") {
        return relative(rest, now.with_timezone(&tz), round_up);
    }
    if let Ok(time) = DateTime::parse_from_rfc3339(text) {
        return Ok(time.with_timezone(&tz));
    }
    if let Ok(date) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return round(local(date.and_hms_opt(0, 0, 0).unwrap(), tz)?, 'd', round_up);
    }
    for format in ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(time) = NaiveDateTime::parse_from_str(text, format) {
            return local(time, tz);
        }
    }
    bail!("時刻として読めない。now-7d、now/d、2026-12-20、2026-12-20 09:00 のように書く")
}

fn relative(mut rest: &str, mut time: DateTime<Tz>, round_up: bool) -> Result<DateTime<Tz>> {
    while let Some(op) = rest.chars().next() {
        rest = &rest[op.len_utf8()..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (amount, tail) = rest.split_at(digits);
        let unit = tail.chars().next().context("単位が無い")?;
        rest = &tail[unit.len_utf8()..];
        match op {
            '+' | '-' => {
                let amount: i64 = amount.parse().context("数が無いか大きすぎる")?;
                time = shift(time, if op == '-' { -amount } else { amount }, unit)?;
            }
            '/' if amount.is_empty() => time = round(time, unit, round_up)?,
            _ => bail!("now の後ろは +、-、/ で続ける"),
        }
    }
    Ok(time)
}

fn shift(time: DateTime<Tz>, amount: i64, unit: char) -> Result<DateTime<Tz>> {
    let months = |count: i64| {
        let by = Months::new(u32::try_from(count.unsigned_abs())?);
        let moved = if count < 0 { time.checked_sub_months(by) } else { time.checked_add_months(by) };
        moved.context("期間が範囲外")
    };
    let seconds = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86400,
        'w' => 7 * 86400,
        'M' => return months(amount),
        'y' => return months(amount.checked_mul(12).context("期間が範囲外")?),
        _ => bail!("単位は s、m、h、d、w、M、y のどれか"),
    };
    let duration = amount.checked_mul(seconds).and_then(Duration::try_seconds).context("期間が範囲外")?;
    // 日と週は、夏時間をまたいでも同じ時刻にする
    if seconds >= 86400 {
        let moved = time.naive_local().checked_add_signed(duration).context("期間が範囲外")?;
        return local(moved, time.timezone());
    }
    time.checked_add_signed(duration).context("期間が範囲外")
}

fn round(time: DateTime<Tz>, unit: char, up: bool) -> Result<DateTime<Tz>> {
    let date = time.date_naive();
    let hms = |h, m, s| date.and_hms_opt(h, m, s).unwrap();
    let naive = time.naive_local();
    let midnight = |date: NaiveDate| date.and_hms_opt(0, 0, 0).unwrap();
    use chrono::Timelike;
    let start = match unit {
        's' => hms(naive.hour(), naive.minute(), naive.second()),
        'm' => hms(naive.hour(), naive.minute(), 0),
        'h' => hms(naive.hour(), 0, 0),
        'd' => midnight(date),
        'w' => midnight(date - Duration::days(date.weekday().num_days_from_monday().into())),
        'M' => midnight(date.with_day(1).unwrap()),
        'y' => midnight(NaiveDate::from_ymd_opt(date.year(), 1, 1).unwrap()),
        _ => bail!("単位は s、m、h、d、w、M、y のどれか"),
    };
    let start = local(start, time.timezone())?;
    if up { Ok(shift(start, 1, unit)? - Duration::milliseconds(1)) } else { Ok(start) }
}

fn local(time: NaiveDateTime, tz: Tz) -> Result<DateTime<Tz>> {
    tz.from_local_datetime(&time).earliest().context("この時間帯に存在しない時刻")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(from: &str, to: &str) -> Result<(String, String)> {
        let now = DateTime::parse_from_rfc3339("2026-12-19T16:30:00Z").unwrap().to_utc(); // 日本は 20 日 1:30
        let range = TimeRange::parse(from, to, now, chrono_tz::Asia::Tokyo)?;
        Ok((range.from.to_rfc3339(), range.to.to_rfc3339()))
    }

    #[test]
    fn 相対期間をダッシュボードの時間帯の日付で丸める() {
        assert_eq!(range("now-6d/d", "now").unwrap(),
            ("2026-12-14T00:00:00+09:00".into(), "2026-12-20T01:30:00+09:00".into()));
        assert_eq!(range("now-1d/d", "now-1d/d").unwrap(),
            ("2026-12-19T00:00:00+09:00".into(), "2026-12-19T23:59:59.999+09:00".into()));
    }

    #[test]
    fn 日付だけの指定は一日全体を表す() {
        assert_eq!(range("2026-12-18", "2026-12-18").unwrap(),
            ("2026-12-18T00:00:00+09:00".into(), "2026-12-18T23:59:59.999+09:00".into()));
    }

    #[test]
    fn 読めない時刻と逆向きの期間を断る() {
        for (from, to) in [("昨日", "now"), ("now-", "now"), ("now-1x", "now"), ("now", "now-1h"), ("now-99999999999999999d", "now")] {
            assert!(range(from, to).is_err(), "{from} 〜 {to}");
        }
    }
}
