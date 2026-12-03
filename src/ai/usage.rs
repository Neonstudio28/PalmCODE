//! A local record of what each run used: tokens, cost, and time.
//!
//! One JSON line per run in Palm's data folder. Nothing here leaves the Mac,
//! and no prompt or reply text is stored.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate, Utc};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};

use super::types::{ProviderConfig, TokenUsage};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub at: DateTime<Utc>,
    pub provider: String,
    pub provider_name: String,
    pub model: String,
    pub input: u64,
    pub output: u64,
    #[serde(default)]
    pub reasoning: u64,
    #[serde(default)]
    pub cached: u64,
    /// USD. `None` when the price is not known; a subscription run is `Some(0)`
    /// only if the tool itself reported no charge.
    #[serde(default)]
    pub cost: Option<f64>,
    #[serde(default)]
    pub seconds: f64,
    /// Ran on a subscription or account, through its command-line tool.
    #[serde(default)]
    pub subscription: bool,
}

impl Entry {
    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.reasoning
    }
}

struct Log {
    path: PathBuf,
    /// Loaded on first use, then kept in step with the file.
    entries: Option<Vec<Entry>>,
    /// Bumps on every change, so views know when to recompute.
    revision: u64,
}

static LOG: Lazy<Mutex<Log>> = Lazy::new(|| {
    Mutex::new(Log { path: default_path(), entries: None, revision: 0 })
});

fn default_path() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("palm-usage-test-{}.jsonl", std::process::id()))
    }
    #[cfg(not(test))]
    {
        dirs::data_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Library/Application Support"))
            .join("Palm")
            .join("usage.jsonl")
    }
}

fn read(path: &PathBuf) -> Vec<Entry> {
    std::fs::read_to_string(path)
        .map(|text| text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect())
        .unwrap_or_default()
}

impl Log {
    fn entries(&mut self) -> &mut Vec<Entry> {
        if self.entries.is_none() {
            self.entries = Some(read(&self.path));
        }
        self.entries.as_mut().expect("just loaded")
    }

    fn append(&mut self, entry: Entry) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        }
        writeln!(file, "{}", serde_json::to_string(&entry).map_err(std::io::Error::other)?)?;
        self.entries().push(entry);
        self.revision += 1;
        Ok(())
    }
}

/// Record a finished run. Runs that used nothing are not recorded.
pub fn record(provider: &ProviderConfig, model: &str, usage: &TokenUsage, reported_cost: Option<f64>, elapsed: Duration) {
    if usage.total() == 0 {
        return;
    }
    // A subscription is not billed by the token: a run through a vendor's
    // own tool costs only what that tool reports, never an estimate from
    // the API's price list.
    let cost = match provider.agent {
        Some(_) => reported_cost,
        None => reported_cost.or_else(|| provider.model(model).and_then(|m| m.cost_estimate(usage))),
    };
    let entry = Entry {
        at: Utc::now(),
        provider: provider.id.clone(),
        provider_name: provider.name.clone(),
        model: model.to_string(),
        input: usage.input_tokens,
        output: usage.output_tokens,
        reasoning: usage.reasoning_tokens,
        cached: usage.cached_tokens,
        cost,
        seconds: elapsed.as_secs_f64(),
        subscription: provider.agent.is_some(),
    };
    if let Ok(mut log) = LOG.lock() {
        let _ = log.append(entry);
    }
}

pub fn revision() -> u64 {
    LOG.lock().map(|log| log.revision).unwrap_or(0)
}

pub fn entries() -> Vec<Entry> {
    LOG.lock().map(|mut log| log.entries().clone()).unwrap_or_default()
}

/// Erase the history.
pub fn clear() -> Result<(), String> {
    let mut log = LOG.lock().map_err(|_| "Usage history is busy.".to_string())?;
    match std::fs::remove_file(&log.path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Could not clear usage history: {e}")),
    }
    log.entries = Some(Vec::new());
    log.revision += 1;
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Totals {
    pub runs: u64,
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cached: u64,
    /// The sum of the runs whose cost is known.
    pub cost: f64,
    /// Runs with no known price, so `cost` is a floor when this is not zero.
    pub unpriced: u64,
    pub seconds: f64,
}

impl Totals {
    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.reasoning
    }

    fn add(&mut self, entry: &Entry) {
        self.runs += 1;
        self.input += entry.input;
        self.output += entry.output;
        self.reasoning += entry.reasoning;
        self.cached += entry.cached;
        self.seconds += entry.seconds;
        match entry.cost {
            Some(cost) => self.cost += cost,
            None => self.unpriced += 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRow {
    pub provider_name: String,
    pub provider: String,
    pub model: String,
    pub totals: Totals,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub totals: Totals,
    /// Most tokens first.
    pub models: Vec<ModelRow>,
    /// One per day in the range, oldest first, including days with no use.
    pub days: Vec<(NaiveDate, Totals)>,
}

/// Summarise the last `days` days, today included, in local time.
pub fn summarise(entries: &[Entry], days: u32, today: NaiveDate) -> Summary {
    let days = days.max(1);
    let first = today - chrono::Duration::days(days as i64 - 1);
    let mut by_day: BTreeMap<NaiveDate, Totals> = (0..days as i64).map(|d| (first + chrono::Duration::days(d), Totals::default())).collect();
    let mut by_model: BTreeMap<(String, String), ModelRow> = BTreeMap::new();
    let mut totals = Totals::default();
    for entry in entries {
        let day = entry.at.with_timezone(&Local).date_naive();
        let Some(slot) = by_day.get_mut(&day) else {
            continue;
        };
        slot.add(entry);
        totals.add(entry);
        by_model
            .entry((entry.provider.clone(), entry.model.clone()))
            .or_insert_with(|| ModelRow {
                provider_name: entry.provider_name.clone(),
                provider: entry.provider.clone(),
                model: entry.model.clone(),
                totals: Totals::default(),
            })
            .totals
            .add(entry);
    }
    let mut models: Vec<ModelRow> = by_model.into_values().collect();
    models.sort_by(|a, b| b.totals.tokens().cmp(&a.totals.tokens()));
    Summary { totals, models, days: by_day.into_iter().collect() }
}

/// `1234567` → `1.23M`.
pub fn compact(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1_000.0),
        1_000_000..=999_999_999 => format!("{:.2}M", n as f64 / 1_000_000.0),
        _ => format!("{:.2}B", n as f64 / 1_000_000_000.0),
    }
}

pub fn dollars(amount: f64) -> String {
    if amount > 0.0 && amount < 0.01 {
        "<$0.01".to_string()
    } else {
        format!("${amount:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn entry(day: u32, model: &str, input: u64, output: u64, cost: Option<f64>) -> Entry {
        Entry {
            at: Local.with_ymd_and_hms(2026, 11, day, 12, 0, 0).unwrap().with_timezone(&Utc),
            provider: "openai".into(),
            provider_name: "OpenAI".into(),
            model: model.into(),
            input,
            output,
            reasoning: 0,
            cached: 0,
            cost,
            seconds: 2.0,
            subscription: false,
        }
    }

    #[test]
    fn summarises_by_day_and_model_within_the_range() {
        let entries = vec![
            entry(1, "a", 100, 10, Some(0.5)),   // outside a 7-day window ending the 16th
            entry(10, "a", 1_000, 100, Some(1.0)),
            entry(16, "a", 2_000, 200, Some(2.0)),
            entry(16, "b", 9_000, 900, None),
        ];
        let today = NaiveDate::from_ymd_opt(2026, 11, 16).unwrap();
        let s = summarise(&entries, 7, today);
        assert_eq!(s.days.len(), 7);
        assert_eq!(s.days.first().unwrap().0, NaiveDate::from_ymd_opt(2026, 11, 10).unwrap());
        assert_eq!(s.totals.runs, 3);
        assert_eq!(s.totals.input, 12_000);
        assert_eq!(s.totals.cost, 3.0);
        assert_eq!(s.totals.unpriced, 1);
        assert_eq!(s.models[0].model, "b");
        assert_eq!(s.days.last().unwrap().1.runs, 2);
        assert_eq!(s.days[1].1.runs, 0);
    }

    #[test]
    fn records_append_and_clear() {
        let mut provider = ProviderConfig::custom("selftest", "Self Test", "https://example.com/v1");
        let mut model = super::super::types::ModelInfo::simple("m", "M");
        model.input_price = Some(2.0);
        model.output_price = Some(10.0);
        provider.models.push(model);

        clear().unwrap();
        let before = revision();
        record(&provider, "m", &TokenUsage::default(), None, Duration::from_secs(1));
        assert_eq!(entries().len(), 0, "an empty run is not recorded");

        let usage = TokenUsage { input_tokens: 1_000_000, output_tokens: 100_000, reasoning_tokens: 100_000, cached_tokens: 0 };
        record(&provider, "m", &usage, None, Duration::from_secs(3));
        record(&provider, "unknown-model", &usage, None, Duration::from_secs(3));
        record(&provider, "m", &usage, Some(0.25), Duration::from_secs(3));
        let all = entries();
        assert_eq!(all.len(), 3);
        // 1M in at $2 + 0.2M out (reasoning bills as output) at $10.
        assert_eq!(all[0].cost, Some(4.0));
        assert_eq!(all[1].cost, None);
        assert_eq!(all[2].cost, Some(0.25));
        assert!(revision() > before);

        // The file is the source of truth and holds no message text.
        let path = LOG.lock().unwrap().path.clone();
        let on_disk = read(&path);
        assert_eq!(on_disk, all);

        clear().unwrap();
        assert!(entries().is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(compact(950), "950");
        assert_eq!(compact(12_340), "12.3K");
        assert_eq!(compact(1_234_567), "1.23M");
        assert_eq!(dollars(0.004), "<$0.01");
        assert_eq!(dollars(12.5), "$12.50");
        assert_eq!(dollars(0.0), "$0.00");
    }
}
