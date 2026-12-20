//! パネルの定義から、Grafana の画面が送るのと同じ形のクエリを作る。

use std::{collections::HashMap, sync::LazyLock};

use anyhow::{Context, Result, bail};
use chrono::Offset;
use regex::{Captures, Regex};
use serde_json::{Value, json};

use crate::timerange::TimeRange;

/// 折りたたんだ行の中も含めて、画面の順にパネルを並べる
pub fn panels(dashboard: &Value) -> Vec<&Value> {
    dashboard["panels"].as_array().into_iter().flatten()
        .flat_map(|panel| std::iter::once(panel).chain(panel["panels"].as_array().into_iter().flatten()))
        .filter(|panel| panel["type"] != "row")
        .collect()
}

/// ダッシュボードの変数の今の値
pub struct Variables(HashMap<String, Result<Vec<String>, String>>);

impl Variables {
    pub fn from_dashboard(dashboard: &Value) -> Self {
        Self(dashboard["templating"]["list"].as_array().into_iter().flatten().filter_map(|variable| {
            let name = variable["name"].as_str()?;
            let current = &variable["current"]["value"];
            let values: Vec<String> = match variable["type"].as_str() {
                Some("constant" | "textbox") => variable["query"].as_str().map(str::to_owned).into_iter().collect(),
                _ => current.as_array().map_or(std::slice::from_ref(current), Vec::as_slice).iter()
                    .filter_map(Value::as_str).map(str::to_owned).collect(),
            };
            let values = if values.is_empty() {
                Err("値が選ばれていない".to_owned())
            } else if values.iter().any(|value| value == "$__all") {
                variable["allValue"].as_str().filter(|all| !all.is_empty()).map(|all| vec![all.to_owned()])
                    .ok_or("「すべて」の展開には対応していない".to_owned())
            } else {
                Ok(values)
            };
            Some((name.to_owned(), values))
        }).collect())
    }

    /// 保存された値が無く、画面が開くときに SQLite へ問い合わせて決める変数と、そのクエリ
    pub fn unresolved<'a>(&self, dashboard: &'a Value) -> Vec<(&'a str, Value)> {
        dashboard["templating"]["list"].as_array().into_iter().flatten().filter_map(|variable| {
            let (name, sql) = (variable["name"].as_str()?, variable["query"].as_str()?);
            let sqlite = variable["type"] == "query" && variable["datasource"]["type"] == "frser-sqlite-datasource";
            (sqlite && self.0.get(name)?.is_err()).then(|| (name, json!({
                "refId": "A", "datasource": variable["datasource"], "queryType": "table",
                "queryText": sql, "rawQueryText": sql, "timeColumns": [],
            })))
        }).collect()
    }

    /// 画面と同じく、候補の先頭を選ぶ
    pub fn resolve(&mut self, name: &str, results: &Value) {
        let value = match &results["A"]["frames"][0]["data"]["values"][0][0] {
            Value::String(value) => Ok(vec![value.clone()]),
            Value::Number(value) => Ok(vec![value.to_string()]),
            _ => Err(format!("候補が無い {}", results["A"]["error"].as_str().unwrap_or_default())),
        };
        self.0.insert(name.to_owned(), value);
    }

    /// 変数ではない `$` はそのまま残す
    fn expand(&self, text: &str, builtin: impl Fn(&str) -> Option<String>) -> Result<String> {
        static REFERENCE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\$\{(?<name>\w+)(?::(?<format>\w+))?\}|\$(?<plain>\w+)|\[\[(?<old>\w+)\]\]").unwrap());
        let mut failure = None;
        let expanded = REFERENCE.replace_all(text, |found: &Captures| {
            let name = ["name", "plain", "old"].iter().find_map(|group| found.name(group)).unwrap().as_str();
            if let Some(value) = builtin(name) { return value; }
            let values = match self.0.get(name) {
                Some(Ok(values)) => formatted(values, found.name("format").map(|format| format.as_str())),
                Some(Err(reason)) => Err(reason.clone()),
                None => return found[0].to_owned(),
            };
            values.unwrap_or_else(|reason| { failure = Some(format!("変数 {name}: {reason}")); String::new() })
        }).into_owned();
        match failure { Some(reason) => bail!(reason), None => Ok(expanded) }
    }
}

fn formatted(values: &[String], format: Option<&str>) -> Result<String, String> {
    let quoted = |escape: &dyn Fn(&str) -> String| values.iter().map(|value| escape(value)).collect::<Vec<_>>().join(",");
    Ok(match (format, values) {
        (Some("sqlstring"), _) => quoted(&|value| format!("'{}'", value.replace('\'', "''"))),
        (Some("singlequote"), _) => quoted(&|value| format!("'{}'", value.replace('\'', "\\'"))),
        (Some("doublequote"), _) => quoted(&|value| format!("\"{}\"", value.replace('"', "\\\""))),
        (Some("csv" | "raw"), _) => values.join(","),
        (Some("pipe"), _) => values.join("|"),
        (None | Some("regex"), [value]) => value.clone(),
        (None | Some("regex"), _) => format!("({})", values.join("|")),
        (Some(other), _) => return Err(format!("書式 {other} には対応していない")),
    })
}

fn map_strings(value: &Value, f: &impl Fn(&str) -> Result<String>) -> Result<Value> {
    Ok(match value {
        Value::String(text) => f(text)?.into(),
        Value::Array(items) => items.iter().map(|item| map_strings(item, f)).collect::<Result<Vec<_>>>()?.into(),
        Value::Object(fields) => Value::Object(fields.iter()
            .map(|(key, item)| Ok((key.clone(), map_strings(item, f)?))).collect::<Result<_>>()?),
        other => other.clone(),
    })
}

/// 画面の幅の代わりに、期間をこの数に分けた粒度で読む。状態の帯は細切れの変化を落とさないように細かくする
fn max_data_points(panel: &Value) -> i64 {
    match panel["type"].as_str() {
        Some("state-timeline" | "status-history") => 1440,
        _ => 100,
    }
}

/// 「直近 24 時間」のような、パネル独自の期間。画面と同じく、絶対時刻で期間を選んだときは使わない
pub fn time_range(panel: &Value, range: &TimeRange) -> Result<TimeRange> {
    if panel["timeShift"].as_str().is_some_and(|shift| !shift.is_empty()) { bail!("期間をずらす設定（timeShift）には対応していない"); }
    match panel["timeFrom"].as_str().filter(|from| !from.is_empty()) {
        Some(from) if range.relative => {
            let from = if from.starts_with("now") { from.to_owned() } else { format!("now-{from}") };
            TimeRange::parse(&from, "now", range.now, range.to.timezone())
        }
        _ => Ok(*range),
    }
}

pub fn queries(panel: &Value, variables: &Variables, range: &TimeRange) -> Result<Vec<Value>> {
    let points = max_data_points(panel);
    let interval_ms = (range.millis() / points).max(panel["interval"].as_str().and_then(duration_ms).unwrap_or(1000));
    let builtin = |name: &str| Some(match name {
        "__from" => range.from.timestamp_millis().to_string(),
        "__to" => range.to.timestamp_millis().to_string(),
        "__range" => format!("{}s", range.millis() / 1000),
        "__range_s" => (range.millis() / 1000).to_string(),
        "__range_ms" => range.millis().to_string(),
        _ => return None,
    });
    let mut queries = Vec::new();
    for target in panel["targets"].as_array().into_iter().flatten().filter(|target| target["hide"] != true) {
        let datasource = if target["datasource"].is_object() { &target["datasource"] } else { &panel["datasource"] };
        let prometheus = datasource["type"] == "prometheus";
        let mut query = map_strings(target, &|text| variables.expand(text, |name| match name {
            // Prometheus の刻みはデータソース側が決めるので、展開も任せる
            "__interval" | "__interval_ms" if prometheus => None,
            "__interval" => Some(format!("{}ms", interval_ms)),
            "__interval_ms" => Some(interval_ms.to_string()),
            _ => builtin(name),
        }))?;
        let fields = query.as_object_mut().context("クエリの定義がオブジェクトではない")?;
        if !datasource.is_object() { bail!("データソースの指定が無い"); }
        fields.insert("datasource".into(), map_strings(datasource, &|text| variables.expand(text, builtin))?);
        if fields.get("interval").is_none_or(|v| v.as_str().is_none_or(str::is_empty)) && panel["interval"].is_string() {
            fields.insert("interval".into(), panel["interval"].clone());
        }
        fields.insert("intervalMs".into(), interval_ms.into());
        fields.insert("maxDataPoints".into(), points.into());
        // 1 日ごとの集計を、UTC ではなくこの時間帯の 0 時で区切る
        fields.insert("utcOffsetSec".into(), json!(range.to.offset().fix().local_minus_utc()));
        queries.push(query);
    }
    Ok(queries)
}

fn duration_ms(text: &str) -> Option<i64> {
    let text = text.trim_start_matches('>');
    let split = text.find(|c: char| !c.is_ascii_digit())?;
    let unit = match &text[split..] { "ms" => 1, "s" => 1000, "m" => 60_000, "h" => 3_600_000, "d" => 86_400_000, "w" => 604_800_000, _ => return None };
    text[..split].parse::<i64>().ok()?.checked_mul(unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range() -> TimeRange {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-20T00:00:00Z").unwrap().to_utc();
        TimeRange::parse("now-1h", "now", now, chrono_tz::Asia::Tokyo).unwrap()
    }

    #[test]
    fn 変数と期間をクエリへ入れ_prometheus_の刻みは残す() {
        let dashboard = json!({ "templating": { "list": [
            { "name": "device", "type": "query", "current": { "value": "phone" } },
            { "name": "stage", "type": "custom", "current": { "value": ["a", "b"] } },
        ] } });
        let panel = json!({ "type": "timeseries", "interval": "1d", "datasource": { "type": "prometheus", "uid": "x" }, "targets": [
            { "refId": "A", "expr": "m{d=\"$device\",s=~\"${stage:regex}\"}[$__range] / y[$__interval] # $1" }, { "refId": "B", "hide": true },
        ] });
        let queries = queries(&panel, &Variables::from_dashboard(&dashboard), &range()).unwrap();
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0]["expr"], "m{d=\"phone\",s=~\"(a|b)\"}[3600s] / y[$__interval] # $1");
        assert_eq!(queries[0]["interval"], "1d");
        assert_eq!(queries[0]["utcOffsetSec"], 32400);
        assert_eq!(queries[0]["datasource"]["uid"], "x");
    }

    #[test]
    fn パネル独自の期間は_相対期間で読むときだけ使う() {
        let panel = json!({ "timeFrom": "24h" });
        assert_eq!(time_range(&panel, &range()).unwrap().millis(), 86_400_000);
        let absolute = TimeRange::parse("2026-12-18", "2026-12-19", range().now, chrono_tz::Asia::Tokyo).unwrap();
        assert_eq!(time_range(&panel, &absolute).unwrap().from, absolute.from);
    }

    #[test]
    fn 保存された値が無い変数は問い合わせの先頭を選び_sql_の文字列として埋め込む() {
        let dashboard = json!({ "templating": { "list": [{ "name": "account", "type": "query", "current": {},
            "datasource": { "type": "frser-sqlite-datasource", "uid": "x" }, "query": "SELECT id" }] } });
        let mut variables = Variables::from_dashboard(&dashboard);
        assert_eq!(variables.unresolved(&dashboard)[0].1["queryText"], "SELECT id");
        variables.resolve("account", &json!({ "A": { "frames": [{ "data": { "values": [["it's", "b"]] } }] } }));
        let panel = json!({ "datasource": { "uid": "x" }, "targets": [{ "queryText": "id = ${account:sqlstring}" }] });
        assert_eq!(queries(&panel, &variables, &range()).unwrap()[0]["queryText"], "id = 'it''s'");
    }

    #[test]
    fn 展開できない変数は理由を添えて断る() {
        let dashboard = json!({ "templating": { "list": [{ "name": "host", "type": "query", "current": { "value": ["$__all"] } }] } });
        let panel = json!({ "datasource": { "uid": "x" }, "targets": [{ "expr": "up{host=~\"$host\"}" }] });
        let error = queries(&panel, &Variables::from_dashboard(&dashboard), &range()).unwrap_err();
        assert!(error.to_string().contains("host"));
    }
}
