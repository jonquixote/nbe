//! The numbers of a chart (SPEC §7.20, v0.4.46 row 70), out of a file the show
//! has: lines that go along the years, or along anything else.
//!
//! Two kinds of file are read. A table (`.csv`), as any spreadsheet saves one:
//! the first column is what the lines go along, every other one is a line. And
//! `.json`, which has the same with its own words: a title, what must always
//! stand under it, where it is from, units, and more than one case of a line
//! ("as usual", "with twice as much") to be seen beside each other.
//!
//! A line that is said not to be for air is left out here, where the file is
//! read: nothing later can show it.
//!
//! Preflight and the render node read a file by this one reader, so what the
//! one lets through the other shows. A file is from anywhere: how much there is
//! of it is looked at before room is made for it, and no number in it is one
//! that an axis cannot be made for.

use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// The most lines, and cases of each, a chart has.
pub const SERIES_MOST: usize = 8;
pub const CASES_MOST: usize = 3;
/// The most points a line has, and how large a file may be.
pub const POINTS_MOST: usize = 20_000;
pub const BYTES_MOST: u64 = 8 << 20;
/// The most columns and cells of a table, those with words too.
const COLUMNS_MOST: usize = 64;
const CELLS_MOST: usize = 2_000_000;
/// The largest number there is on a chart, and the smallest that is not
/// nothing: between them every axis has round parts.
const LARGEST: f64 = 1e15;
const SMALLEST: f64 = 1e-9;
/// The most letters of anything it says.
const WORDS_MOST: usize = 200;

/// What a file says, checked: every line has as many points as there are places
/// along, two or more, and a number at one of them at least.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartData {
    pub title: String,
    /// What stands with it wherever it is shown ("not a forecast").
    pub label: String,
    pub source: String,
    pub along: Along,
    /// One, with no name, when a line has no more than one.
    pub cases: Vec<String>,
    pub series: Vec<Series>,
}

/// What the lines go along, from the first to the last.
#[derive(Debug, Clone, PartialEq)]
pub struct Along {
    pub at: Vec<f64>,
    is: Is,
}

#[derive(Debug, Clone, PartialEq)]
enum Is {
    /// Years, or any other numbers.
    Numbers,
    /// Days, counted from 1970.
    Days,
    /// Names, as far from one another.
    Names(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub id: String,
    pub name: String,
    pub unit: String,
    /// What the file says its axis goes from and to.
    given: Option<(f64, f64)>,
    /// By case, then along; `None` where there is no number.
    pub values: Vec<Vec<Option<f64>>>,
}

/// An axis: from, to, and how far one of its lines is from the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    pub from: f64,
    pub to: f64,
    pub step: f64,
}

/// The point of a line that is worth a dot, and what stands beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub at: usize,
    pub says: String,
}

/// What there is to choose of a chart, for a board.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ChartFacts {
    pub title: String,
    pub lines: Vec<ChartLine>,
    pub cases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ChartLine {
    pub id: String,
    pub name: String,
}

impl ChartData {
    pub fn facts(&self) -> ChartFacts {
        let line = |s: &Series| ChartLine {
            id: s.id.clone(),
            name: s.name.clone(),
        };
        ChartFacts {
            title: self.title.clone(),
            lines: self.series.iter().map(line).collect(),
            cases: self
                .cases
                .iter()
                .filter(|c| !c.is_empty())
                .cloned()
                .collect(),
        }
    }

    pub fn read(file: &Path) -> Result<Self, String> {
        let gone = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => "The file is not there.".to_string(),
            _ => "It cannot be read.".to_string(),
        };
        // Something else than a file might never end, or never begin.
        if !std::fs::metadata(file).map_err(gone)?.is_file() {
            return Err("It is no file.".into());
        }
        let mut bytes = Vec::new();
        let open = std::fs::File::open(file).map_err(gone)?;
        open.take(BYTES_MOST + 1)
            .read_to_end(&mut bytes)
            .map_err(gone)?;
        if bytes.len() as u64 > BYTES_MOST {
            return Err(TOO_LARGE.into());
        }
        let text = String::from_utf8(bytes).map_err(|_| NO_TABLE.to_string())?;
        // What Excel puts before a table.
        let text = text.trim_start_matches('\u{feff}');
        let json = file.extension().is_some_and(|e| e == "json");
        if json {
            Self::from_json(text)
        } else {
            Self::from_csv(text)
        }
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|_| NO_TABLE.to_string())?;
        let along = ["years", "along", "x", "dates"]
            .iter()
            .find_map(|k| v.get(k)?.as_array())
            .ok_or("It does not say what its lines go along.")?;
        rows_there(along.len())?;
        let along: Vec<String> = along.iter().map(plain).collect();
        let named = |v: &Value| Some((words(v.get("id")?), words(v.get("label")?)));
        let cases: Vec<(String, String)> = match v.get("scenarios").or_else(|| v.get("cases")) {
            Some(all) => all
                .as_array()
                .and_then(|all| all.iter().map(named).collect())
                .ok_or("Its scenarios have no id and label.")?,
            None => Vec::new(),
        };
        cases_there(cases.len())?;
        let mut lines = Vec::new();
        let none = Vec::new();
        let all = v.get("series").and_then(Value::as_array).unwrap_or(&none);
        let off = Some(&Value::Bool(false));
        let on_air = |s: &&Value| s.get("suggestedOnAir").or_else(|| s.get("onAir")) != off;
        lines_there(all.iter().filter(on_air).count())?;
        for s in all.iter().filter(on_air) {
            let (id, name) = match named(s) {
                Some(named) => named,
                None => return Err("One of its lines has no id and label.".into()),
            };
            let row = |v: Option<&Value>| -> Result<Vec<Option<f64>>, String> {
                let all = v.and_then(Value::as_array);
                let all = all.ok_or_else(|| format!("{name} has no numbers."))?;
                if all.len() != along.len() {
                    return Err(not_each(&name, along.len()));
                }
                Ok(all.iter().map(|v| number(&plain(v), false)).collect())
            };
            let values = s.get("values");
            let values = match cases.is_empty() {
                true => vec![row(values)?],
                false => cases
                    .iter()
                    .map(|(id, _)| row(values.and_then(|v| v.get(id))))
                    .collect::<Result<_, _>>()?,
            };
            let end = |k: &str| s.get(k).and_then(Value::as_f64);
            lines.push(Series {
                id,
                unit: words(s.get("unit").unwrap_or(&Value::Null)),
                given: end("axisMin").zip(end("axisMax")),
                values,
                name,
            });
        }
        let says = |names: &[&str]| {
            let said = names.iter().find_map(|k| v.get(k));
            words(said.unwrap_or(&Value::Null))
        };
        Self {
            title: says(&["title"]),
            label: says(&["onAirLabel", "note"]),
            source: says(&["sourceLine", "source"]),
            along: Along::of(&along),
            cases: match cases.is_empty() {
                true => vec![String::new()],
                false => cases.into_iter().map(|(_, name)| name).collect(),
            },
            series: lines,
        }
        .checked()
    }

    pub fn from_csv(text: &str) -> Result<Self, String> {
        let mut said = [String::new(), String::new(), String::new()];
        let mut rows = text;
        // Before the table there may be lines of words.
        while let Some(line) = rows.trim_start().strip_prefix('#') {
            let (line, rest) = line.split_once('\n').unwrap_or((line, ""));
            rows = rest;
            let Some((what, words)) = line.split_once(':') else {
                continue;
            };
            let names = ["title", "label", "source"];
            let what = what.trim().to_lowercase();
            if let Some(i) = names.iter().position(|n| *n == what) {
                said[i] = short(words);
            }
        }
        let first = rows.trim_start().lines().next().unwrap_or("");
        let count = |c: char| first.matches(c).count();
        let by = [',', ';', '\t']
            .into_iter()
            .max_by_key(|c| (count(*c), *c == ','))
            .unwrap_or(',');
        let mut rows = cells(rows.trim_start(), by)?.into_iter();
        let head = rows.next().unwrap_or_default();
        let rows: Vec<Vec<String>> = rows.filter(|r| r.iter().any(|c| !c.is_empty())).collect();
        // With semicolons between its cells it writes 3,14.
        let table = Table {
            head,
            rows,
            comma: by == ';',
        };
        let [title, label, source] = said;
        let (along, cases, series) = match table.is_long() {
            Some(at) => table.long(at)?,
            None => table.wide()?,
        };
        Self {
            title,
            label,
            source,
            along: Along::of(&along),
            cases,
            series,
        }
        .checked()
    }

    fn checked(mut self) -> Result<Self, String> {
        let points = self.along.at.len();
        for s in &self.series {
            if s.values.iter().any(|v| v.len() != points) {
                return Err(not_each(&s.name, points));
            }
            if s.values
                .iter()
                .flatten()
                .flatten()
                .any(|v| v.abs() > LARGEST)
            {
                return Err(format!(
                    "{} has a number that is too large to show.",
                    s.name
                ));
            }
        }
        if self.along.at.iter().any(|x| x.abs() > LARGEST) {
            return Err("It goes along numbers that are too large to show.".into());
        }
        // A column of words is no line.
        let any = |s: &Series| s.values.iter().any(|v| v.iter().any(Option::is_some));
        self.series.retain(any);
        if self.series.is_empty() || points == 0 {
            return Err("There are no numbers in it to show.".into());
        }
        self.in_order();
        let points = self.along.at.len();
        if points < 2 {
            return Err("It has numbers for one place only: a line needs two.".into());
        }
        rows_there(points)?;
        lines_there(self.series.len())?;
        cases_there(self.cases.len())?;
        Ok(self)
    }

    /// Numbers and days go up, whichever way the file has them; the later of
    /// two for one place is the one that counts.
    fn in_order(&mut self) {
        let at = &self.along.at;
        if at.windows(2).all(|w| w[0] < w[1]) {
            return;
        }
        let mut by: Vec<usize> = (0..at.len()).collect();
        by.sort_by(|a, b| at[*a].total_cmp(&at[*b]).then(a.cmp(b)));
        let last = |i: usize| by.get(i + 1).is_none_or(|next| at[*next] != at[by[i]]);
        let by: Vec<usize> = (0..by.len()).filter(|i| last(*i)).map(|i| by[i]).collect();
        for line in self.series.iter_mut().flat_map(|s| &mut s.values) {
            *line = by.iter().map(|i| line[*i]).collect();
        }
        self.along.at = by.iter().map(|i| self.along.at[*i]).collect();
    }

    /// Whether all its lines are of one thing, so that they can stand on one
    /// axis as they are.
    pub fn one_unit(&self, shown: &[usize]) -> bool {
        let mut units = shown.iter().map(|i| &self.series[*i].unit);
        let first = units.next();
        first.is_some_and(|u| !u.is_empty() || shown.len() == 1) && units.all(|u| Some(u) == first)
    }

    /// The point of a line that is worth a dot: the highest, if it has one on
    /// its way, with where that is; of one that only goes up or down the last,
    /// with what it is.
    pub fn mark(&self, series: usize, case: usize) -> Option<Mark> {
        let line = &self.series[series].values[case];
        let there = || {
            line.iter()
                .enumerate()
                .filter_map(|(i, v)| Some((i, (*v)?)))
        };
        let (first, last) = (there().next()?, there().next_back()?);
        let top = there().fold(first, |a, b| if b.1 > a.1 { b } else { a });
        let low = there().fold(first, |a, b| if b.1 < a.1 { b } else { a });
        if first.0 == last.0 || top.1 == low.1 {
            return None;
        }
        let ends = (last.0 - first.0) / 50;
        let on_its_way = top.0 > first.0 + ends && top.0 + ends < last.0;
        // A line that goes up and down all the time has no one top.
        let stands_out = top.1 - first.1.max(last.1) > 0.04 * (top.1 - low.1);
        Some(if on_its_way && stands_out {
            Mark {
                at: top.0,
                says: self.along.name(self.along.at[top.0]),
            }
        } else {
            Mark {
                at: last.0,
                says: said(last.1),
            }
        })
    }
}

const NO_TABLE: &str = "It has no table in it that can be read.";
const TOO_LARGE: &str = "It is too large for a chart.";

fn not_each(name: &str, places: usize) -> String {
    format!("{name} does not have one number for each of its {places} places.")
}

/// Whether there are no more rows, lines and cases than a chart shows.
fn rows_there(n: usize) -> Result<(), String> {
    match n > POINTS_MOST {
        true => Err(format!(
            "It has {n} rows; a chart shows up to {POINTS_MOST}."
        )),
        false => Ok(()),
    }
}

fn lines_there(n: usize) -> Result<(), String> {
    match n > SERIES_MOST {
        true => Err(format!(
            "It has {n} lines; a chart shows up to {SERIES_MOST}."
        )),
        false => Ok(()),
    }
}

fn cases_there(n: usize) -> Result<(), String> {
    match n > CASES_MOST {
        true => Err(format!(
            "It has {n} cases of each line; a chart shows up to {CASES_MOST}."
        )),
        false => Ok(()),
    }
}

impl Series {
    /// The lowest and the highest of all its cases.
    pub fn ends(&self) -> (f64, f64) {
        let all = self.values.iter().flatten().flatten();
        all.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(*v), b.max(*v))
        })
    }

    /// Its axis: as the file has it, when that takes in all of its numbers.
    pub fn scale(&self, lines_most: usize) -> Scale {
        let (low, high) = self.ends();
        // One that has no parts that could be told apart is none.
        let is_one = |from: f64, to: f64| {
            let most = from.abs().max(to.abs());
            most <= LARGEST && to - from >= SMALLEST.max(most * 1e-6)
        };
        match self.given {
            Some((from, to)) if is_one(from, to) && from <= low && to >= high => {
                Scale::given(from, to, lines_most)
            }
            _ => Scale::round(low, high, lines_most),
        }
    }
}

impl Scale {
    /// From and to as they are given, in the roundest parts there are.
    pub fn given(from: f64, to: f64, most: usize) -> Self {
        let step = |n: usize| (to - from) / n as f64;
        let odd = |n: &usize| {
            let step = step(*n);
            let first = step / 10f64.powf(step.log10().floor());
            let is = |all: &[f64]| all.iter().any(|m| (m - first).abs() < 1e-6);
            let odd = if is(&[1.0, 2.0, 2.5, 5.0, 10.0]) {
                0
            } else if is(&[4.0]) {
                1
            } else if is(&[1.5, 3.0, 6.0, 8.0]) {
                2
            } else {
                3
            };
            (odd, most.saturating_sub(*n))
        };
        let n = (2..=most.max(2)).min_by_key(odd).unwrap_or(2);
        Self {
            from,
            to,
            step: step(n),
        }
    }

    /// Round ones that take in `low` and `high`: from nothing on, unless all
    /// the numbers are far from it.
    pub fn round(low: f64, high: f64, most: usize) -> Self {
        let far = low > high * 2.0 / 3.0 || high < low * 2.0 / 3.0;
        let (mut low, mut high) = match far {
            true => (low, high),
            false => (low.min(0.0), high.max(0.0)),
        };
        if high - low <= 1e-9 * high.abs().max(low.abs()) {
            let much = if low == 0.0 { 1.0 } else { low.abs() * 0.1 };
            (low, high) = (low - much, high + much);
        }
        let mut step = round_up((high - low) / most.max(1) as f64);
        loop {
            let (from, to) = ((low / step).floor() * step, (high / step).ceil() * step);
            if ((to - from) / step).round() as usize <= most.max(1) + 1 {
                return Self { from, to, step };
            }
            step = round_up(step * 1.01);
        }
    }

    /// Where its lines are, and what stands beside each.
    pub fn lines(&self) -> Vec<(f64, String)> {
        let n = ((self.to - self.from) / self.step).round() as usize;
        let largest = self.from.abs().max(self.to.abs());
        let (by, sign) = match largest {
            m if m >= 1e12 => (1e12, "T"),
            m if m >= 1e9 => (1e9, "B"),
            m if m >= 1e6 => (1e6, "M"),
            m if m >= 1e4 => (1e3, "K"),
            _ => (1.0, ""),
        };
        let places = (0..=6)
            .find(|p| {
                let far = self.step / by * 10f64.powi(*p);
                (far - far.round()).abs() < 1e-6 * far.abs().max(1.0)
            })
            .unwrap_or(6) as usize;
        (0..=n)
            .map(|i| self.from + self.step * i as f64)
            .map(|v| {
                let v = if v.abs() < self.step * 1e-9 { 0.0 } else { v };
                let sign = if v == 0.0 { "" } else { sign };
                let places = if v == 0.0 { 0 } else { places };
                (v, format!("{}{sign}", grouped(v / by, places)))
            })
            .collect()
    }
}

/// The next of 1, 2, 2.5, 5 and ten times those that is not less than `v`.
fn round_up(v: f64) -> f64 {
    let ten = 10f64.powf(v.log10().floor());
    let first = [1.0, 2.0, 2.5, 5.0, 10.0];
    let next = first.into_iter().find(|m| m * ten >= v * (1.0 - 1e-9));
    next.unwrap_or(10.0) * ten
}

/// 1234567.8 as 1,234,567.8.
fn grouped(v: f64, places: usize) -> String {
    let all = format!("{:.places$}", v.abs());
    let (whole, part) = match all.split_once('.') {
        Some((whole, part)) => (whole, format!(".{part}")),
        None => (all.as_str(), String::new()),
    };
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let minus = if v < 0.0 { "-" } else { "" };
    format!("{minus}{out}{part}")
}

/// A number as it is read out: 27, 8.3, 0.45, 1,280, 12.4M.
pub fn said(v: f64) -> String {
    let (by, sign) = match v.abs() {
        m if m >= 1e12 => (1e12, "T"),
        m if m >= 1e9 => (1e9, "B"),
        m if m >= 1e6 => (1e6, "M"),
        m if m >= 1e5 => (1e3, "K"),
        _ => (1.0, ""),
    };
    let v = v / by;
    let places = match v.abs() {
        m if m >= 9.95 || m == 0.0 => 0,
        m if m >= 0.995 => 1,
        _ => 2,
    };
    let out = grouped(v, places);
    let out = match out.contains('.') {
        true => out.trim_end_matches('0').trim_end_matches('.'),
        false => &out,
    };
    format!("{out}{sign}")
}

impl Along {
    /// Numbers when all of them are, days when all are written 2026-12-27 or
    /// 2026-12, names otherwise.
    fn of(all: &[String]) -> Self {
        let every = |f: fn(&str) -> Option<f64>| all.iter().map(|s| f(s)).collect();
        let numbers: Option<Vec<f64>> = every(|s| number(s, false));
        if let Some(at) = numbers {
            return Self {
                at,
                is: Is::Numbers,
            };
        }
        let days: Option<Vec<f64>> = every(day);
        match days {
            Some(at) => Self { at, is: Is::Days },
            None => Self {
                at: (0..all.len()).map(|i| i as f64).collect(),
                is: Is::Names(all.iter().map(|s| short(s)).collect()),
            },
        }
    }

    pub fn ends(&self) -> (f64, f64) {
        (self.at[0], self.at[self.at.len() - 1])
    }

    /// Where `x` is, of the way: 0 at the first, 1 at the last.
    pub fn part(&self, x: f64) -> f64 {
        let (a, b) = self.ends();
        (x - a) / (b - a)
    }

    /// Whether every step is as long as every other.
    pub fn is_even(&self) -> bool {
        let (a, b) = self.ends();
        let step = (b - a) / (self.at.len() - 1) as f64;
        let near = |(i, x): (usize, &f64)| (x - a - step * i as f64).abs() < step * 1e-3;
        self.at.iter().enumerate().all(near)
    }

    /// What a place is called: 2028, May 2026.
    pub fn name(&self, x: f64) -> String {
        match &self.is {
            // A year has no comma in it.
            Is::Numbers if x.fract() == 0.0 && (1000.0..3000.0).contains(&x) => format!("{x}"),
            Is::Numbers => said(x),
            Is::Days => {
                let (y, m, d) = date(x);
                let close = self.ends().1 - self.ends().0 < 370.0;
                match close && !self.is_monthly() {
                    true => format!("{d} {}", MONTHS[m - 1]),
                    false => format!("{} {y}", MONTHS[m - 1]),
                }
            }
            Is::Names(all) => all.get(x.round() as usize).cloned().unwrap_or_default(),
        }
    }

    fn is_monthly(&self) -> bool {
        self.at.iter().all(|x| date(*x).2 == 1)
    }

    /// The places that are named under it, `most` of them or fewer.
    pub fn lines(&self, most: usize) -> Vec<(f64, String)> {
        let most = most.max(2);
        let (a, b) = self.ends();
        match &self.is {
            Is::Numbers => {
                let steps = |step: f64| {
                    let first = (a / step - 1e-9).ceil() as i64;
                    let last = (b / step + 1e-9).floor() as i64;
                    (first, last)
                };
                let mut step = round_up((b - a) / most as f64);
                // Years are whole.
                if self.at.iter().all(|x| x.fract() == 0.0) {
                    step = step.max(1.0).ceil();
                }
                while steps(step).1 - steps(step).0 + 1 > most as i64 {
                    step = round_up(step * 1.01);
                }
                let (first, last) = steps(step);
                let name = |x: f64| match (1000.0..3000.0).contains(&a) && x.fract() == 0.0 {
                    true => format!("{x}"),
                    false => {
                        let places = (0..=4).find(|p| (step * 10f64.powi(*p)).fract().abs() < 1e-6);
                        grouped(x, places.unwrap_or(4) as usize)
                    }
                };
                (first..=last)
                    .map(|i| i as f64 * step)
                    .map(|x| (x, name(x)))
                    .collect()
            }
            Is::Days => self.dates(most),
            Is::Names(all) => {
                let step = all.len().div_ceil(most);
                let every = (0..all.len()).step_by(step);
                every.map(|i| (i as f64, all[i].clone())).collect()
            }
        }
    }

    /// The first days of years or months, or days.
    fn dates(&self, most: usize) -> Vec<(f64, String)> {
        let (a, b) = self.ends();
        let ((y0, ..), (y1, ..)) = (date(a), date(b));
        let there = |x: &f64| (a..=b).contains(x);
        for step in [1, 3, 6, 12, 24, 60, 120, 240, 600, 1200] {
            let from = i64::from(y0) - i64::from(y0).rem_euclid((step / 12).max(1));
            let months = (from * 12..(i64::from(y1) + 1) * 12).step_by(step as usize);
            let at: Vec<f64> = months
                .map(|m| from_date(m.div_euclid(12) as i32, m.rem_euclid(12) as usize + 1, 1))
                .filter(there)
                .collect();
            if at.len() > most {
                continue;
            }
            // Too few months to go by: by days.
            if step == 1 && at.len() < 3 {
                break;
            }
            let name = |x: f64| {
                let (y, m, _) = date(x);
                match step >= 12 {
                    true => format!("{y}"),
                    false => format!("{} {y}", MONTHS[m - 1]),
                }
            };
            return at.into_iter().map(|x| (x, name(x))).collect();
        }
        let step = ((b - a) / (most - 1) as f64).ceil().max(1.0);
        let n = ((b - a) / step).floor() as usize;
        let name = |x: f64| {
            let (_, m, d) = date(x);
            format!("{d} {}", MONTHS[m - 1])
        };
        let at = (0..=n).map(|i| a + step * i as f64);
        at.map(|x| (x, name(x))).collect()
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// 2026-12-27, or 2026-12, in days from 1970.
fn day(s: &str) -> Option<f64> {
    let s = s.trim();
    // A time after the date is let be.
    let s = s.split(['T', ' ']).next()?;
    let mut parts = s.split('-');
    let (y, m) = (parts.next()?, parts.next()?);
    let d = parts.next().unwrap_or("1");
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 {
        return None;
    }
    let (y, m, d) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| from_date(y, m, d))
}

/// Days from 1970 of a date, and back (Howard Hinnant's sums).
fn from_date(y: i32, m: usize, d: u32) -> f64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m as i64 + 9) % 12) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) as f64
}

fn date(days: f64) -> (i32, usize, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y as i32, m as usize, d as u32)
}

/// A JSON value as a cell of a table.
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn words(v: &Value) -> String {
    short(v.as_str().unwrap_or(""))
}

/// On one line, and not longer than a line can be.
fn short(s: &str) -> String {
    let one: Vec<&str> = s.split_whitespace().collect();
    one.join(" ").chars().take(WORDS_MOST).collect()
}

/// A cell as a number: $1,234.50, 12 %, and 3,14 where that is how it is
/// written (`comma`). `None` for one that is empty, or words. What is as good
/// as nothing is nothing.
fn number(s: &str, comma: bool) -> Option<f64> {
    let s = s.trim().trim_start_matches(['$', '€', '£']);
    let s = s.trim_end_matches('%').trim();
    let (point, group) = if comma { (',', '.') } else { ('.', ',') };
    let kept = s.chars().filter(|c| *c != group && !c.is_whitespace());
    let s: String = kept
        .map(|c| match c {
            c if c == point => '.',
            '\u{2212}' => '-',
            c => c,
        })
        .collect();
    // `inf` and `nan` are numbers to Rust.
    let digits = s.chars().any(|c| c.is_ascii_digit());
    let v: f64 = s.parse().ok().filter(|v: &f64| digits && v.is_finite())?;
    Some(if v.abs() < SMALLEST { 0.0 } else { v })
}

/// The rows of a table, a quoted cell being one whatever is in it.
fn cells(text: &str, by: char) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut count = 0;
    let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut all = text.chars().peekable();
    while let Some(c) = all.next() {
        match c {
            '"' if quoted && all.peek() == Some(&'"') => {
                cell.push('"');
                all.next();
            }
            '"' => quoted = !quoted,
            c if quoted => cell.push(c),
            c if c == by => {
                row.push(std::mem::take(&mut cell).trim().to_string());
                count += 1;
                if row.len() >= COLUMNS_MOST {
                    return Err(format!("It has more than {COLUMNS_MOST} columns."));
                }
            }
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell).trim().to_string());
                rows.push(std::mem::take(&mut row));
                count += 1;
            }
            c => cell.push(c),
        }
        if count > CELLS_MOST {
            return Err(TOO_LARGE.into());
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell.trim().to_string());
        rows.push(row);
    }
    Ok(rows)
}

struct Table {
    head: Vec<String>,
    rows: Vec<Vec<String>>,
    comma: bool,
}

/// Where a table that has one number in a row has what.
struct Columns {
    series: usize,
    value: usize,
    name: Option<usize>,
    unit: Option<usize>,
    case: Option<usize>,
    case_name: Option<usize>,
    on_air: Option<usize>,
}

type Lines = (Vec<String>, Vec<String>, Vec<Series>);

impl Table {
    fn cell<'a>(&self, row: &'a [String], at: usize) -> &'a str {
        row.get(at).map_or("", String::as_str)
    }

    fn column(&self, names: &[&str]) -> Option<usize> {
        let is = |n: &str| self.head.iter().position(|h| h.eq_ignore_ascii_case(n));
        names.iter().find_map(|n| is(n))
    }

    /// One number in a row, with a column for whose it is.
    fn is_long(&self) -> Option<Columns> {
        Some(Columns {
            series: self.column(&["series_id", "series"])?,
            value: self.column(&["value"])?,
            name: self.column(&["series_label", "series_name"]),
            unit: self.column(&["unit"]),
            case: self.column(&["scenario_id", "scenario", "case"]),
            case_name: self.column(&["scenario_label", "scenario_name"]),
            on_air: self.column(&["suggested_on_air", "on_air"]),
        })
    }

    /// The first column is what it goes along, every other one a line; a unit
    /// is in brackets after the name.
    fn wide(&self) -> Result<Lines, String> {
        rows_there(self.rows.len())?;
        let along = self.rows.iter().map(|r| self.cell(r, 0).to_string());
        let series = self.head.iter().enumerate().skip(1).map(|(i, head)| {
            let (name, unit) = match head.strip_suffix(')').and_then(|h| h.rsplit_once('(')) {
                Some((name, unit)) if !name.trim().is_empty() => (short(name), short(unit)),
                _ => (short(head), String::new()),
            };
            let values = self
                .rows
                .iter()
                .map(|r| number(self.cell(r, i), self.comma));
            Series {
                id: format!("{i}"),
                name,
                unit,
                given: None,
                values: vec![values.collect()],
            }
        });
        Ok((along.collect(), vec![String::new()], series.collect()))
    }

    fn long(&self, at: Columns) -> Result<Lines, String> {
        let place = |all: &mut Vec<String>, new: &str| {
            all.iter().position(|a| a == new).unwrap_or_else(|| {
                all.push(new.to_string());
                all.len() - 1
            })
        };
        let (mut along, mut cases, mut ids) = (Vec::new(), Vec::new(), Vec::new());
        let mut places = HashMap::new();
        let (mut names, mut heads) = (Vec::new(), Vec::new());
        let mut points = Vec::new();
        for row in &self.rows {
            let on = at
                .on_air
                .map_or("yes", |i| self.cell(row, i))
                .to_lowercase();
            if ["no", "false", "0"].contains(&on.as_str()) {
                continue;
            }
            let x = self.cell(row, 0);
            let x = *places.entry(x).or_insert_with(|| {
                along.push(x.to_string());
                along.len() - 1
            });
            let of = |i: Option<usize>| i.map_or("", |i| self.cell(row, i));
            let (case, series) = (
                place(&mut cases, of(at.case)),
                place(&mut ids, of(Some(at.series))),
            );
            if case == names.len() {
                names.push(short(of(at.case_name.or(at.case))));
            }
            if series == heads.len() {
                heads.push((short(of(at.name.or(Some(at.series)))), short(of(at.unit))));
            }
            if ids.len() > SERIES_MOST || cases.len() > CASES_MOST || along.len() > POINTS_MOST {
                return Err(format!(
                    "It has more than {SERIES_MOST} lines, {CASES_MOST} cases of each or {POINTS_MOST} places along: a chart shows no more."
                ));
            }
            points.push((
                series,
                case,
                x,
                number(self.cell(row, at.value), self.comma),
            ));
        }
        let blank = vec![vec![None; along.len()]; cases.len()];
        let mut series: Vec<Series> = ids
            .into_iter()
            .zip(heads)
            .map(|(id, (name, unit))| Series {
                id,
                name,
                unit,
                given: None,
                values: blank.clone(),
            })
            .collect();
        for (s, c, x, v) in points {
            series[s].values[c][x] = v;
        }
        Ok((along, names, series))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "title": "Business as usual against double the resources",
      "onAirLabel": "Model scenario, not a forecast",
      "sourceLine": "pyWorldX, a World3 computer model",
      "years": [1900, 1950, 2000, 2050, 2100],
      "scenarios": [{"id": "bau", "label": "Business as usual"}, {"id": "double", "label": "Double the resources"}],
      "series": [
        {"id": "population", "label": "World population", "unit": "billion people", "suggestedOnAir": true, "axisMin": 0, "axisMax": 12,
         "values": {"bau": [1.6, 2.7, 6.3, 7, 2.9], "double": [1.6, 2.7, 6.3, 9.9, 5.1]}},
        {"id": "food", "label": "Food", "unit": "kg", "suggestedOnAir": false,
         "values": {"bau": [1, 2, 3, 4, 5], "double": [1, 2, 3, 4, 5]}},
        {"id": "left", "label": "Resources left", "unit": "percent", "axisMin": 0, "axisMax": 200,
         "values": {"bau": [100, 97, 77, 17, 11.8], "double": [200, 197, 177, 64, 26.6]}}
      ]
    }"#;

    #[test]
    fn a_file_with_its_own_words_is_read_and_what_is_not_for_air_is_not_in_it() {
        let c = ChartData::from_json(SAMPLE).unwrap();
        assert_eq!(c.label, "Model scenario, not a forecast");
        assert_eq!(c.source, "pyWorldX, a World3 computer model");
        assert_eq!(c.cases, ["Business as usual", "Double the resources"]);
        let names: Vec<_> = c.series.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["World population", "Resources left"]);
        assert_eq!(c.series[1].values[1][4], Some(26.6));
        assert!(!c.one_unit(&[0, 1]) && c.one_unit(&[0]));
    }

    #[test]
    fn a_dot_is_at_the_top_and_says_when_or_at_the_end_and_says_how_much() {
        let c = ChartData::from_json(SAMPLE).unwrap();
        let marks = [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(s, k)| c.mark(s, k).unwrap());
        let says = marks.each_ref().map(|m| (m.at, m.says.as_str()));
        assert_eq!(says, [(3, "2050"), (3, "2050"), (4, "12"), (4, "27")]);
        // Nothing stands out of what does not change.
        let flat = ChartData::from_csv("year,a\n2000,5\n2001,5\n2002,5\n").unwrap();
        assert_eq!(flat.mark(0, 0), None);
    }

    #[test]
    fn an_axis_as_it_is_given_is_cut_in_round_parts() {
        let steps = |to: f64| Scale::given(0.0, to, 4).step;
        assert_eq!(
            [12.0, 6.0, 200.0, 4.0, 100.0].map(steps),
            [4.0, 2.0, 50.0, 1.0, 25.0]
        );
        let says: Vec<_> = Scale::given(0.0, 12.0, 4)
            .lines()
            .into_iter()
            .map(|l| l.1)
            .collect();
        assert_eq!(says, ["0", "4", "8", "12"]);
    }

    #[test]
    fn an_axis_nobody_gave_takes_in_all_and_begins_at_nothing_unless_that_is_far() {
        let of = |a, b| {
            let s = Scale::round(a, b, 4);
            (s.from, s.to)
        };
        assert_eq!(of(3.0, 87.0), (0.0, 100.0));
        assert_eq!(of(-3.0, 5.0), (-4.0, 6.0));
        assert_eq!(of(98.0, 104.0), (98.0, 104.0));
        assert_eq!(of(7.0, 7.0).0 < 7.0, of(7.0, 7.0).1 > 7.0);
        assert_eq!(of(0.0, 0.0), (-1.0, 1.0));
        // One that does not take in the numbers is not used.
        let c = ChartData::from_json(&SAMPLE.replace("\"axisMax\": 12", "\"axisMax\": 5")).unwrap();
        assert_eq!(c.series[0].scale(4).to, 10.0);
    }

    #[test]
    fn numbers_are_written_as_they_are_read() {
        let lines = |a, b| {
            Scale::round(a, b, 4)
                .lines()
                .into_iter()
                .map(|l| l.1)
                .collect::<Vec<_>>()
        };
        assert_eq!(lines(0.0, 40_000.0), ["0", "10K", "20K", "30K", "40K"]);
        assert_eq!(
            lines(0.0, 8000.0),
            ["0", "2,000", "4,000", "6,000", "8,000"]
        );
        assert_eq!(lines(0.0, 0.9), ["0", "0.25", "0.50", "0.75", "1.00"]);
        assert_eq!(lines(0.0, 3.2e9), ["0", "1B", "2B", "3B", "4B"]);
        let all = [26.6, 8.27, 0.451, 1280.4, 12.4e6, 3.0, 0.0, -4.25];
        let says = all.map(said);
        assert_eq!(
            says,
            ["27", "8.3", "0.45", "1,280", "12M", "3", "0", "-4.2"]
        );
    }

    #[test]
    fn a_table_is_read_as_a_spreadsheet_saves_it() {
        let c = from_file(
            "table.csv",
            "\u{feff}# Title: Homes and rents\n# Source: City of Harbour\nYear,Homes built,\"Rent, a month (dollars)\",Remarks\r\n2021,\"1,200\",$900,first\r\n2020,1100,,\r\n2022,900,\"$1,050.50\",\r\n",
        )
        .unwrap();
        assert_eq!(
            (c.title.as_str(), c.source.as_str()),
            ("Homes and rents", "City of Harbour")
        );
        // In order, whichever way it was, and without the column of words.
        assert_eq!(c.along.at, [2020.0, 2021.0, 2022.0]);
        assert_eq!(c.series.len(), 2);
        assert_eq!(
            c.series[0].values[0],
            [Some(1100.0), Some(1200.0), Some(900.0)]
        );
        assert_eq!(
            (c.series[1].name.as_str(), c.series[1].unit.as_str()),
            ("Rent, a month", "dollars")
        );
        assert_eq!(c.series[1].values[0], [None, Some(900.0), Some(1050.5)]);
    }

    #[test]
    fn a_table_with_semicolons_has_commas_in_its_numbers() {
        let c =
            ChartData::from_csv("Monat;Wert\n2024-01;3,5\n2024-02;1.004,25\n2024-03;4\n").unwrap();
        assert_eq!(c.series[0].values[0], [Some(3.5), Some(1004.25), Some(4.0)]);
        assert_eq!(c.along.name(c.along.at[1]), "Feb 2024");
    }

    #[test]
    fn a_table_with_one_number_in_a_row_is_put_together() {
        let c = ChartData::from_csv(
            "year,scenario_id,scenario_label,series_id,series_label,value,unit,suggested_on_air\n1900,bau,As usual,pop,World population,1.6,billion,yes\n1901,bau,As usual,pop,World population,1.7,billion,yes\n1900,two,Twice,pop,World population,1.6,billion,yes\n1901,two,Twice,pop,World population,1.9,billion,yes\n1900,bau,As usual,food,Food,3,kg,no\n",
        )
        .unwrap();
        assert_eq!(c.cases, ["As usual", "Twice"]);
        assert_eq!(c.series.len(), 1);
        assert_eq!(
            c.series[0].values,
            [[Some(1.6), Some(1.7)], [Some(1.6), Some(1.9)]]
        );
    }

    #[test]
    fn places_along_are_named_at_round_years_dates_and_by_their_names() {
        let named = |all: &[&str], most: usize| {
            let along = Along::of(&all.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            along
                .lines(most)
                .into_iter()
                .map(|l| l.1)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            named(&["1900", "2100"], 5),
            ["1900", "1950", "2000", "2050", "2100"]
        );
        assert_eq!(named(&["1900", "2100"], 9).len(), 9);
        assert_eq!(
            named(&["2019", "2023"], 9),
            ["2019", "2020", "2021", "2022", "2023"]
        );
        assert_eq!(
            named(&["2020-03-15", "2024-02-01"], 5),
            ["2021", "2022", "2023", "2024"]
        );
        assert_eq!(
            named(&["2024-01-01", "2024-04-30"], 5),
            ["Jan 2024", "Feb 2024", "Mar 2024", "Apr 2024"]
        );
        assert_eq!(
            named(&["2024-12-27", "2024-12-31"], 5),
            ["27 Dec", "28 Dec", "29 Dec", "30 Dec", "31 Dec"]
        );
        assert_eq!(
            named(&["Mon", "Tue", "Wed", "Thu", "Fri"], 3),
            ["Mon", "Wed", "Fri"]
        );
        for days in [0.0, 59.0, 60.0, 19_782.0, -25_567.0] {
            let (y, m, d) = date(days);
            assert_eq!(from_date(y, m, d), days);
        }
        assert_eq!(date(19_782.0), (2024, 2, 29));
    }

    /// Read as a file of its own.
    fn from_file(name: &str, text: &str) -> Result<ChartData, String> {
        let dir = std::env::temp_dir().join(format!("nbe-chart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        std::fs::write(&file, text).unwrap();
        let read = ChartData::read(&file);
        std::fs::remove_file(&file).unwrap();
        read
    }

    #[test]
    fn a_file_that_is_too_much_is_refused_before_there_is_room_made_for_it() {
        let wide = format!("year{}\n1,2\n2,3\n", ",a".repeat(3_000_000));
        assert_eq!(
            ChartData::from_csv(&wide).unwrap_err(),
            "It has more than 64 columns."
        );
        let long = format!("year,a\n{}", "1,1\n".repeat(1_000_001));
        assert_eq!(ChartData::from_csv(&long).unwrap_err(), TOO_LARGE);
        let rows: String = (0..20_001).map(|i| format!("{i},1\n")).collect();
        let says = "It has 20001 rows; a chart shows up to 20000.";
        assert_eq!(
            ChartData::from_csv(&format!("x,a\n{rows}")).unwrap_err(),
            says
        );
        let all = vec!["1"; 20_001].join(",");
        let json = format!(
            r#"{{"x": [{all}], "series": [{{"id": "a", "label": "A", "values": [{all}]}}]}}"#
        );
        assert_eq!(ChartData::from_json(&json).unwrap_err(), says);
        let line = r#"{"id": "a", "label": "A", "values": [1, 2]}"#;
        let json = format!(r#"{{"x": [1, 2], "series": [{}]}}"#, [line; 9].join(","));
        assert!(ChartData::from_json(&json)
            .unwrap_err()
            .starts_with("It has 9 lines"));
        // One that is written over and over is read to its limit and no further.
        let much = " ".repeat(BYTES_MOST as usize + 1);
        assert_eq!(from_file("much.csv", &much).unwrap_err(), TOO_LARGE);
        assert_eq!(
            ChartData::read(Path::new("/dev/zero")).unwrap_err(),
            "It is no file."
        );
        assert_eq!(
            ChartData::read(Path::new("/")).unwrap_err(),
            "It is no file."
        );
        assert_eq!(
            ChartData::read(Path::new("/none.csv")).unwrap_err(),
            "The file is not there."
        );
        // As many places as there may be, in no order, are found at once.
        let rows: String = (0..60_000)
            .map(|i| format!("{},{},{i}\n", (i * 7919) % 20_000, i / 20_000))
            .collect();
        let c = ChartData::from_csv(&format!("x,series,value\n{rows}")).unwrap();
        assert_eq!((c.series.len(), c.along.at.len()), (3, 20_000));
    }

    #[test]
    fn whatever_the_numbers_are_there_are_a_few_lines_for_them() {
        let all = [
            0.0,
            5e-324,
            1e-300,
            1e-12,
            1e-9,
            0.1,
            1.0,
            1.0 + f64::EPSILON,
            1.000001,
            3.0,
            9.99e14,
            1e15,
            1e15 - 0.125,
            2e15,
            1e300,
            f64::MAX,
        ];
        let all: Vec<f64> = all.iter().flat_map(|v| [*v, -*v]).collect();
        let mut read = 0;
        for a in &all {
            for b in &all {
                // As its numbers, as its axis, and as what they go along.
                let text = format!(
                    r#"{{"x": [{a:e}, {b:e}, 5], "series": [{{"id": "a", "label": "A", "axisMin": {a:e}, "axisMax": {b:e}, "values": [{a:e}, {b:e}, null]}}]}}"#
                );
                let c = match ChartData::from_json(&text) {
                    Ok(c) => c,
                    Err(e) => {
                        assert!(a.abs().max(b.abs()) > LARGEST || a == b, "{text}: {e}");
                        continue;
                    }
                };
                read += 1;
                for most in 1..12 {
                    let scale = c.series[0].scale(most);
                    let lines = scale.lines();
                    assert!(
                        (2..=most.max(2) + 2).contains(&lines.len()),
                        "{text}: {scale:?}"
                    );
                    assert!(lines.iter().all(|l| l.0.is_finite()));
                    let (low, high) = c.series[0].ends();
                    let near = 1e-6 * (scale.to - scale.from);
                    assert!(
                        scale.from <= low + near && scale.to >= high - near,
                        "{text}: {scale:?}"
                    );
                    assert!(c.along.lines(most).len() <= most.max(2), "{text}");
                }
                assert!(c
                    .along
                    .at
                    .iter()
                    .all(|x| (0.0..=1.0).contains(&c.along.part(*x))));
                c.mark(0, 0);
            }
        }
        assert!(read > 500, "{read}");
    }

    #[test]
    fn what_cannot_be_shown_says_why() {
        let says = |text: &str| ChartData::from_csv(text).unwrap_err();
        assert_eq!(says(""), "There are no numbers in it to show.");
        assert_eq!(
            says("a,b\nx,y\nz,w\n"),
            "There are no numbers in it to show."
        );
        assert!(says("year,a\n2000,1\n").starts_with("It has numbers for one place only"));
        assert!(
            says("y,1,2,3,4,5,6,7,8,9\n1,1,1,1,1,1,1,1,1,1\n2,1,1,1,1,1,1,1,1,1\n")
                .starts_with("It has 9 lines")
        );
        assert_eq!(ChartData::from_json("[1").unwrap_err(), NO_TABLE);
        assert!(ChartData::from_json(
            r#"{"x": [1, 2], "series": [{"id": "a", "label": "A", "values": [1]}]}"#
        )
        .unwrap_err()
        .starts_with("A does not have one number"));
    }
}
