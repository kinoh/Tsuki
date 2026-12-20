//! クエリの結果を、モデルが読む短い表にする。

use std::collections::BTreeMap;

use chrono::{DateTime, TimeZone, Timelike};
use chrono_tz::Tz;
use serde_json::Value;

/// 1 パネルに載せる行数。超えた分は新しいほうを残し、省いた数を書く
const MAX_ROWS: usize = 60;
const MAX_CELL_CHARS: usize = 300;

/// 見出しと説明。値はこの後ろに続ける
pub fn heading(panel: &Value) -> String {
    let title = panel["title"].as_str().filter(|t| !t.is_empty()).map(|title| format!("## {title}\n")).unwrap_or_default();
    let description = panel["description"].as_str().unwrap_or_default().trim();
    if description.is_empty() { title } else { format!("{title}{description}\n") }
}

pub fn results(panel: &Value, results: &Value, tz: Tz) -> String {
    let mut errors = Vec::new();
    let mut series = Series::default();
    let mut instants = Vec::new();
    let mut tables: Vec<Table> = Vec::new();
    for target in panel["targets"].as_array().into_iter().flatten() {
        let Some(ref_id) = target["refId"].as_str() else { continue };
        let result = &results[ref_id];
        if let Some(error) = result["error"].as_str() {
            errors.push(format!("取得失敗（{ref_id}）: {error}\n"));
        }
        let mut labelled = Table::default();
        for frame in result["frames"].as_array().into_iter().flatten().map(Frame) {
            if frame.fields().is_empty() { continue; }
            match frame.kind() {
                Kind::Series => series.add(&frame),
                Kind::Instant if target["format"] == "table" => labelled.add_labelled(&frame),
                Kind::Instant => instants.extend(frame.values().filter_map(|(i, field)| Some((field_name(field), frame.column(i).last()?.clone())))),
                Kind::Table => tables.push(Table::from_frame(&frame)),
            }
        }
        if !labelled.rows.is_empty() { tables.push(labelled); }
    }

    let mut out = errors.concat();
    for (name, value) in &instants {
        let settings = Settings::of(panel, name);
        out += &format!("{}: {}\n", settings.name, settings.with_unit(value, tz));
    }
    if !series.rows.is_empty() {
        out += &if shows_latest(panel) { series.latest(panel, tz) } else { series.table(panel, tz) };
    }
    for mut table in tables {
        table.transform(panel);
        if !table.rows.is_empty() { out += &table.render(panel, tz); }
    }
    if out.is_empty() {
        out = format!("{}\n", panel["fieldConfig"]["defaults"]["noValue"].as_str().unwrap_or("データなし"));
    }
    out
}

/// 画面でも最後の値だけを大きく見せるパネル
fn shows_latest(panel: &Value) -> bool {
    matches!(panel["type"].as_str(), Some("stat" | "gauge" | "bargauge"))
        && panel["options"]["reduceOptions"]["calcs"].as_array().is_none_or(|calcs| calcs.iter().all(|c| c == "lastNotNull" || c == "last"))
}

enum Kind { Series, Instant, Table }

struct Frame<'a>(&'a Value);

impl<'a> Frame<'a> {
    fn fields(&self) -> &'a [Value] {
        self.0["schema"]["fields"].as_array().map_or(&[], Vec::as_slice)
    }
    fn column(&self, index: usize) -> &'a [Value] {
        self.0["data"]["values"][index].as_array().map_or(&[], Vec::as_slice)
    }
    fn values(&self) -> impl Iterator<Item = (usize, &'a Value)> {
        self.fields().iter().enumerate().filter(|(_, field)| field["type"] != "time")
    }
    fn kind(&self) -> Kind {
        let times = self.fields().iter().filter(|f| f["type"] == "time").count();
        let numeric = self.values().all(|(_, f)| f["type"] == "number" || f["type"] == "boolean");
        match self.0["schema"]["meta"]["type"].as_str() {
            Some("numeric-multi" | "numeric-wide") if numeric => Kind::Instant,
            _ if times == 1 && numeric => Kind::Series,
            _ => Kind::Table,
        }
    }
}

fn field_name(field: &Value) -> String {
    let config = &field["config"];
    config["displayName"].as_str().or(config["displayNameFromDS"].as_str()).filter(|n| !n.is_empty())
        .or(field["name"].as_str()).unwrap_or_default().to_owned()
}

fn label_text(field: &Value) -> String {
    field["labels"].as_object().into_iter().flatten()
        .map(|(key, value)| format!("{key}={}", value.as_str().unwrap_or_default())).collect::<Vec<_>>().join(", ")
}

/// 時刻を共有する値の並び。パネル内の全系列を時刻で 1 つの表に合わせる
#[derive(Default)]
struct Series {
    names: Vec<String>,
    rows: BTreeMap<i64, Vec<Value>>,
    step: Option<i64>,
}

impl Series {
    fn add(&mut self, frame: &Frame) {
        let Some((time, field)) = frame.fields().iter().enumerate().find(|(_, f)| f["type"] == "time") else { return };
        if let Some(step) = field["config"]["interval"].as_i64() {
            self.step = Some(self.step.map_or(step, |s| s.min(step)));
        }
        for (index, field) in frame.values() {
            let mut name = field_name(field);
            if self.names.contains(&name) { name = format!("{name} {{{}}}", label_text(field)); }
            self.names.push(name);
            let column = self.names.len() - 1;
            for (at, value) in frame.column(time).iter().zip(frame.column(index)) {
                let (Some(at), false) = (at.as_f64(), value.is_null()) else { continue };
                let row = self.rows.entry(at as i64).or_default();
                row.resize(column, Value::Null);
                row.push(value.clone());
            }
        }
        for row in self.rows.values_mut() { row.resize(self.names.len(), Value::Null); }
    }

    fn latest(&self, panel: &Value, tz: Tz) -> String {
        self.names.iter().enumerate().filter_map(|(column, name)| {
            let (at, row) = self.rows.iter().rev().find(|(_, row)| !row[column].is_null())?;
            let settings = Settings::of(panel, name);
            Some(format!("{}: {}（{}）\n", settings.name, settings.with_unit(&row[column], tz), self.time(*at, tz)))
        }).collect()
    }

    fn daily(&self) -> bool {
        self.step.is_some_and(|step| step % 86_400_000 == 0)
    }

    /// 日ごとの値は日付だけで表す
    fn time(&self, at: i64, tz: Tz) -> String {
        let text = time_text(at, tz);
        if self.daily() { text.trim_end_matches(" 00:00").to_owned() } else { text }
    }

    /// 同じ値が刻みどおりに続く区間は、1 行にまとめる。日ごとの値は期間の合計に見えるのでまとめない
    fn table(&self, panel: &Value, tz: Tz) -> String {
        let mut runs: Vec<(i64, i64, &Vec<Value>)> = Vec::new();
        for (&at, row) in &self.rows {
            match runs.last_mut() {
                Some((_, end, last)) if !self.daily() && *last == row && self.step.is_some_and(|step| at - *end <= step) => *end = at,
                _ => runs.push((at, at, row)),
            }
        }
        let settings: Vec<Settings> = self.names.iter().map(|name| Settings::of(panel, name)).collect();
        // 区間の合計と読み違えないように、まとめた行があるときは刻みを添える
        let merged = runs.iter().any(|(start, end, _)| start != end);
        let time = match self.step { Some(step) if merged => format!("時刻（{}ごとの値。〜は同じ値が続いた区間）", duration_text(step)), _ => "時刻".to_owned() };
        let header = std::iter::once(time).chain(settings.iter().map(Settings::header)).collect();
        let rows = runs.into_iter().map(|(start, end, row)| {
            let time = if start == end { self.time(start, tz) } else { format!("{} 〜 {}", self.time(start, tz), self.time(end, tz)) };
            std::iter::once(time).chain(row.iter().zip(&settings).map(|(value, s)| s.cell(value, tz))).collect()
        }).collect();
        tsv(header, rows, true)
    }
}

#[derive(Default, Clone)]
struct Column {
    name: String,
    /// 値がエポックミリ秒
    time: bool,
}

#[derive(Default)]
struct Table {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
}

impl Table {
    fn from_frame(frame: &Frame) -> Self {
        let columns: Vec<Column> = frame.fields().iter().map(|f| Column { name: field_name(f), time: f["type"] == "time" }).collect();
        let count = (0..columns.len()).map(|i| frame.column(i).len()).max().unwrap_or(0);
        let rows = (0..count).map(|row| (0..columns.len()).map(|i| frame.column(i).get(row).cloned().unwrap_or_default()).collect()).collect();
        Self { columns, rows }
    }

    /// 名前の付いた値を 1 行として足す。初めて見る名前は列を増やす
    fn push(&mut self, cells: impl IntoIterator<Item = (String, Value)>) {
        let mut row = vec![Value::Null; self.columns.len()];
        for (name, value) in cells {
            match self.columns.iter().position(|column| column.name == name) {
                Some(column) => row[column] = value,
                None => { self.columns.push(Column { name, time: false }); row.push(value); }
            }
        }
        self.rows.push(row);
        for row in &mut self.rows { row.resize(self.columns.len(), Value::Null); }
    }

    /// 表形式の瞬間値。画面と同じく、ラベルを列にして 1 系列を 1 行にする。時刻は問い合わせた時刻でしかないので載せない
    fn add_labelled(&mut self, frame: &Frame) {
        for (index, field) in frame.values() {
            let Some(value) = frame.column(index).last() else { continue };
            let labels = field["labels"].as_object().into_iter().flatten().map(|(name, value)| (name.clone(), value.clone()));
            self.push(labels.chain([("Value".to_owned(), value.clone())]));
        }
    }

    /// 画面で列を作り替える変換のうち、読み方に関わるものを同じ順に当てる
    fn transform(&mut self, panel: &Value) {
        for transformation in panel["transformations"].as_array().into_iter().flatten().filter(|t| t["disabled"] != true) {
            let options = &transformation["options"];
            match transformation["id"].as_str() {
                Some("extractFields") if options["format"] == "json" => self.extract(options),
                Some("convertFieldType") => self.convert(options),
                Some("organize") => self.organize(options),
                _ => {}
            }
        }
    }

    /// JSON の列を、その中の項目ごとの列へ開く
    fn extract(&mut self, options: &Value) {
        let Some(source) = self.columns.iter().position(|column| column.name == options["source"]) else { return };
        let keep = options["replace"] != true;
        let before = std::mem::take(self);
        if keep { self.columns = before.columns.clone(); }
        for row in before.rows {
            let parsed = row[source].as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
            let fields = parsed.as_ref().and_then(Value::as_object).cloned().unwrap_or_default();
            let kept = before.columns.iter().zip(&row).filter(|_| keep).map(|(column, value)| (column.name.clone(), value.clone()));
            self.push(kept.chain(fields));
        }
    }

    fn convert(&mut self, options: &Value) {
        for conversion in options["conversions"].as_array().into_iter().flatten() {
            let Some(index) = self.columns.iter().position(|column| column.name == conversion["targetField"]) else { continue };
            let parse: fn(&str) -> Option<Value> = match conversion["destinationType"].as_str() {
                Some("number") => |text| text.parse::<f64>().ok().filter(|n| n.is_finite()).map(Value::from),
                Some("time") => |text| DateTime::parse_from_rfc3339(text).ok().map(|time| time.timestamp_millis().into()),
                _ => continue,
            };
            self.columns[index].time = conversion["destinationType"] == "time";
            for row in &mut self.rows {
                if let Value::String(text) = &row[index] { row[index] = parse(text).unwrap_or_else(|| Value::String(text.clone())); }
            }
        }
    }

    /// 列の非表示・改名・順序
    fn organize(&mut self, options: &Value) {
        let mut order: Vec<usize> = (0..self.columns.len()).filter(|&i| options["excludeByName"][&self.columns[i].name] != true).collect();
        order.sort_by_key(|&i| options["indexByName"][&self.columns[i].name].as_i64().unwrap_or(i64::MAX));
        self.rows = self.rows.iter().map(|row| order.iter().map(|&i| row[i].clone()).collect()).collect();
        self.columns = order.iter().map(|&i| {
            let Column { name, time } = self.columns[i].clone();
            let renamed = options["renameByName"][&name].as_str().filter(|n| !n.is_empty()).map(str::to_owned);
            Column { name: renamed.unwrap_or(name), time }
        }).collect();
    }

    fn render(&self, panel: &Value, tz: Tz) -> String {
        let shown: Vec<usize> = (0..self.columns.len()).filter(|&i| self.rows.iter().any(|row| !row[i].is_null() && row[i] != "")).collect();
        let settings: Vec<Settings> = shown.iter().map(|&i| Settings::of(panel, &self.columns[i].name)).collect();
        let header = shown.iter().zip(&settings)
            .map(|(&i, s)| if self.rows.iter().any(|row| row[i].is_number()) && !self.columns[i].time { s.header() } else { s.name.clone() }).collect();
        let rows = self.rows.iter().map(|row| shown.iter().zip(&settings).map(|(&i, s)| match row[i].as_i64() {
            Some(at) if self.columns[i].time => time_text(at, tz),
            _ => s.cell(&row[i], tz),
        }).collect()).collect();
        tsv(header, rows, false)
    }
}

fn tsv(header: Vec<String>, rows: Vec<Vec<String>>, newest_last: bool) -> String {
    let omitted = rows.len().saturating_sub(MAX_ROWS);
    let mut out = header.join("\t") + "\n";
    if newest_last && omitted > 0 { out += &format!("（古いほうの {omitted} 行は省略。期間を狭めると読める）\n"); }
    let skip = if newest_last { omitted } else { 0 };
    for row in rows.iter().skip(skip).take(MAX_ROWS) { out += &(row.join("\t") + "\n"); }
    if !newest_last && omitted > 0 { out += &format!("（残り {omitted} 行は省略）\n"); }
    out
}

/// 画面での列の見せ方。共通の設定に、列名ごとの上書きを重ねる
struct Settings {
    name: String,
    unit: String,
    decimals: Option<usize>,
    mappings: Value,
}

impl Settings {
    fn of(panel: &Value, column: &str) -> Self {
        let config = &panel["fieldConfig"];
        let mut merged = config["defaults"].clone();
        for rule in config["overrides"].as_array().into_iter().flatten()
            .filter(|rule| rule["matcher"]["id"] == "byName" && rule["matcher"]["options"] == column) {
            for property in rule["properties"].as_array().into_iter().flatten() {
                if let (Some(id), true) = (property["id"].as_str(), merged.is_object()) { merged[id] = property["value"].clone(); }
            }
        }
        Self {
            name: merged["displayName"].as_str().filter(|n| !n.is_empty() && !n.contains("${")).unwrap_or(column).to_owned(),
            unit: merged["unit"].as_str().unwrap_or_default().to_owned(),
            decimals: merged["decimals"].as_u64().map(|d| d.min(12) as usize),
            mappings: merged["mappings"].clone(),
        }
    }

    fn unit_text(&self) -> &str {
        match self.unit.as_str() {
            "none" | "short" | "string" | "locale" => "",
            "dtdurations" | "s" => "秒",
            unit if unit.starts_with("dateTime") => "",
            unit => unit.trim_start_matches("suffix:").trim_start_matches("prefix:").trim(),
        }
    }

    fn header(&self) -> String {
        let unit = self.unit_text();
        if unit.is_empty() || unit == self.name { self.name.clone() } else { format!("{} [{unit}]", self.name) }
    }

    fn with_unit(&self, value: &Value, tz: Tz) -> String {
        let cell = self.cell(value, tz);
        let unit = self.unit_text();
        if unit.is_empty() || self.mapped(value).is_some() { cell } else { format!("{cell} {unit}") }
    }

    /// 値の読み替え（0 → 停止中 など）。空文字への読み替えは見た目の都合なので使わない
    fn mapped(&self, value: &Value) -> Option<&str> {
        let key = match value {
            Value::String(text) => text.clone(),
            Value::Number(n) => number(n.as_f64()?, None),
            Value::Null => String::new(),
            _ => return None,
        };
        self.mappings.as_array()?.iter().find_map(|mapping| match mapping["type"].as_str()? {
            "value" => mapping["options"][&key]["text"].as_str(),
            "range" => {
                let (options, value) = (&mapping["options"], value.as_f64()?);
                let inside = options["from"].as_f64().is_none_or(|from| value >= from) && options["to"].as_f64().is_none_or(|to| value <= to);
                if inside { options["result"]["text"].as_str() } else { None }
            }
            "special" => {
                let matches = match mapping["options"]["match"].as_str()? {
                    "null" => value.is_null(),
                    "nan" => key == "NaN",
                    "null+nan" => value.is_null() || key == "NaN",
                    "empty" => value == "",
                    _ => false,
                };
                if matches { mapping["options"]["result"]["text"].as_str() } else { None }
            }
            _ => None,
        }).filter(|text| !text.is_empty())
    }

    fn cell(&self, value: &Value, tz: Tz) -> String {
        if let Some(text) = self.mapped(value) { return text.to_owned(); }
        let text = match value {
            Value::Null => return String::new(),
            Value::Number(n) if self.unit.starts_with("dateTime") => time_text(n.as_f64().unwrap_or_default() as i64, tz),
            Value::Number(n) => number(n.as_f64().unwrap_or_default(), self.decimals),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        // 表の区切りと紛れないようにする
        let text = text.replace(['\t', '\n', '\r'], " ");
        match text.char_indices().nth(MAX_CELL_CHARS) { Some((end, _)) => format!("{}…", &text[..end]), None => text }
    }
}

fn number(value: f64, decimals: Option<usize>) -> String {
    let text = format!("{value:.*}", decimals.unwrap_or(6));
    if !text.contains('.') { return text; }
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

fn duration_text(millis: i64) -> String {
    let seconds = millis / 1000;
    [(seconds / 3600, "時間"), (seconds / 60 % 60, "分"), (seconds % 60, "秒")].iter()
        .filter(|(amount, _)| *amount > 0).map(|(amount, unit)| format!("{amount}{unit}")).collect()
}

fn time_text(millis: i64, tz: Tz) -> String {
    let Some(time) = tz.timestamp_millis_opt(millis).single() else { return millis.to_string() };
    format_time(time)
}

pub fn format_time(time: DateTime<Tz>) -> String {
    time.format(if time.second() == 0 { "%Y-%m-%d %H:%M" } else { "%Y-%m-%d %H:%M:%S" }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TZ: Tz = chrono_tz::Asia::Tokyo;
    const MIDNIGHT: i64 = 1_797_692_400_000; // 2026-12-20 00:00 +09:00

    fn series(name: &str, step: i64, points: &[(i64, f64)]) -> Value {
        json!({ "schema": { "meta": { "type": "timeseries-multi" }, "fields": [
            { "name": "Time", "type": "time", "config": { "interval": step } },
            { "name": "Value", "type": "number", "config": { "displayNameFromDS": name } },
        ] }, "data": { "values": [points.iter().map(|p| p.0).collect::<Vec<_>>(), points.iter().map(|p| p.1).collect::<Vec<_>>()] } })
    }

    #[test]
    fn 系列を時刻で合わせ_続く値をまとめ_途切れた区間は分ける() {
        let minute = 60_000;
        let panel = json!({ "type": "state-timeline", "targets": [{ "refId": "A" }, { "refId": "B" }] });
        let data = json!({
            "A": { "frames": [series("浅い", minute, &[(MIDNIGHT, 1.), (MIDNIGHT + minute, 1.), (MIDNIGHT + 5 * minute, 1.)])] },
            "B": { "frames": [series("深い", minute, &[(MIDNIGHT + 2 * minute, 1.)])] },
        });
        assert_eq!(results(&panel, &data, TZ), "時刻（1分ごとの値。〜は同じ値が続いた区間）\t浅い\t深い\n\
            2026-12-20 00:00 〜 2026-12-20 00:01\t1\t\n2026-12-20 00:02\t\t1\n2026-12-20 00:05\t1\t\n");
    }

    #[test]
    fn 行が多いときは新しいほうを残して省略を伝える() {
        let points: Vec<(i64, f64)> = (0..70).map(|i| (MIDNIGHT + i * 60_000, i as f64)).collect();
        let text = results(&json!({ "type": "timeseries", "targets": [{ "refId": "A" }] }), &json!({ "A": { "frames": [series("x", 60_000, &points)] } }), TZ);
        assert!(text.contains("古いほうの 10 行は省略"));
        assert!(text.ends_with("2026-12-20 01:09\t69\n"));
        assert!(!text.contains("\t9\n"));
    }

    #[test]
    fn 値の読み替えと単位と欠測を画面の設定に合わせる() {
        let frame = json!({ "schema": { "meta": { "type": "numeric-multi" }, "fields": [
            { "name": "Time", "type": "time" }, { "name": "Value", "type": "number", "config": { "displayNameFromDS": "状態" } },
        ] }, "data": { "values": [[MIDNIGHT], [1]] } });
        let mut panel = json!({ "type": "stat", "targets": [{ "refId": "A" }], "fieldConfig": { "defaults": {
            "unit": "currencyUSD", "noValue": "未記録", "mappings": [{ "type": "value", "options": { "1": { "text": "課金中" } } }] } } });
        let data = json!({ "A": { "frames": [frame] } });
        assert_eq!(results(&panel, &data, TZ), "状態: 課金中\n");
        panel["fieldConfig"]["defaults"]["mappings"] = json!([]);
        assert_eq!(results(&panel, &data, TZ), "状態: 1 currencyUSD\n");
        assert_eq!(results(&panel, &json!({ "A": { "frames": [] } }), TZ), "未記録\n");
    }

    #[test]
    fn ログの_json_を画面と同じ列へ開き_時刻を時間帯に合わせる() {
        let frame = json!({ "schema": { "fields": [{ "name": "Time", "type": "time" }, { "name": "Line", "type": "string" }] },
            "data": { "values": [[-1, -1], ["{\"_time\":\"2026-12-19T15:00:00Z\",\"n\":\"3\",\"who\":\"a\"}", "{\"n\":\"4\",\"who\":\"b\\tc\"}"]] } });
        let panel = json!({ "type": "table", "targets": [{ "refId": "A" }], "fieldConfig": { "defaults": { "unit": "suffix: 件" } }, "transformations": [
            { "id": "extractFields", "options": { "format": "json", "replace": true, "source": "Line" } },
            { "id": "convertFieldType", "options": { "conversions": [
                { "targetField": "_time", "destinationType": "time" }, { "targetField": "n", "destinationType": "number" }] } },
            { "id": "organize", "options": { "indexByName": { "who": 0, "n": 1, "_time": 2 }, "renameByName": { "who": "誰", "n": "件数", "_time": "いつ" } } },
        ] });
        assert_eq!(results(&panel, &json!({ "A": { "frames": [frame] } }), TZ), "誰\t件数 [件]\tいつ\na\t3\t2026-12-20 00:00\nb c\t4\t\n");
    }

    #[test]
    fn 一部のクエリの失敗を_取れた値と一緒に伝える() {
        let panel = json!({ "type": "timeseries", "targets": [{ "refId": "A" }, { "refId": "B" }] });
        let text = results(&panel, &json!({ "A": { "error": "bad query" },
            "B": { "frames": [series("x", 86_400_000, &[(MIDNIGHT - 86_400_000, 2.5), (MIDNIGHT, 2.5)])] } }), TZ);
        assert_eq!(text, "取得失敗（A）: bad query\n時刻\tx\n2026-12-19\t2.5\n2026-12-20\t2.5\n");
    }
}
