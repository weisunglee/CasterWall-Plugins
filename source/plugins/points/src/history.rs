use casterwall_plugin::{load, store, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};

const KEY: &str = "history";
const USERS: usize = 4;
const CHANNELS: usize = 128;
const CLAIMS: usize = 2048;
const ENTRIES: usize = 100;

fn digest(value: &str) -> String {
    Sha256::digest(value)
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn key(channel: &str, claim: &str) -> String {
    digest(&format!("{channel}:{claim}"))
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub login: String,
    pub name: String,
    pub balance: Option<u64>,
    pub updated: Option<i64>,
    balance_day: Option<i64>,
    pub known: Option<u64>,
    pub unknown: u32,
    #[serde(default)]
    pub earned: u64,
    #[serde(default)]
    pub last_claim: Option<i64>,
    #[serde(default)]
    observed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub at: i64,
    pub login: String,
    pub name: String,
    pub amount: Option<u64>,
    pub failure: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Day {
    channels: HashMap<String, Summary>,
    history: VecDeque<Entry>,
    confirmed: HashSet<String>,
    yesterday: HashSet<String>,
}

#[derive(Serialize, Deserialize)]
struct Archive {
    date: i64,
    users: HashMap<String, Day>,
}

pub struct Ledger {
    user: String,
    data: Archive,
    dirty: bool,
    pub error: bool,
    pub unreadable: bool,
}

impl Ledger {
    pub fn open(user: &str, date: i64) -> Self {
        let stored = load(KEY);
        let parsed = serde_json::from_value(stored.clone()).ok();
        let error = parsed.is_none() && !stored.is_null();
        let mut ledger = Self {
            user: digest(user),
            data: parsed.unwrap_or(Archive {
                date,
                users: HashMap::new(),
            }),
            dirty: false,
            error,
            unreadable: error,
        };
        ledger.roll(date);
        if let Some(day) = ledger.data.users.get_mut(&ledger.user) {
            for item in day.channels.values_mut() {
                item.observed |=
                    item.balance_day == Some(date) || item.known.is_some() || item.unknown > 0;
                if item.last_claim.is_none() && (item.known.is_some() || item.unknown > 0) {
                    item.last_claim = Some(
                        day.history
                            .iter()
                            .find(|entry| entry.login == item.login && entry.failure.is_none())
                            .map_or(0, |entry| entry.at),
                    );
                    ledger.dirty = true;
                }
            }
        }
        ledger
    }

    pub fn date(&self) -> i64 {
        self.data.date
    }

    pub fn roll(&mut self, date: i64) -> bool {
        if self.data.date == date {
            return false;
        }
        let previous = self.data.date + 1 == date;
        self.data.users.retain(|_, day| {
            let yesterday = std::mem::take(&mut day.confirmed);
            day.channels.retain(|_, item| {
                item.known = None;
                item.unknown = 0;
                item.earned = 0;
                item.last_claim = None;
                item.observed = false;
                item.balance_day == Some(date - 1)
            });
            day.yesterday = yesterday;
            day.history.clear();
            previous && (!day.yesterday.is_empty() || !day.channels.is_empty())
        });
        self.data.date = date;
        self.dirty = true;
        true
    }

    fn write(&self) -> Result<(), String> {
        store(
            KEY,
            &serde_json::to_value(&self.data).unwrap_or(Value::Null),
        )
    }

    pub fn save(&mut self) {
        if !self.dirty || self.unreadable {
            return;
        }
        let mut saved = self.write();
        if saved.as_ref().is_err_and(|error| error == "size") && self.data.users.len() > 1 {
            self.data.users.retain(|user, _| *user == self.user);
            saved = self.write();
        }
        self.error = saved.is_err();
        self.dirty = self.error;
    }

    pub fn clear(&mut self) {
        if self.unreadable {
            self.data.users.clear();
            self.unreadable = false;
            self.dirty = true;
        } else if let Some(day) = self.data.users.get_mut(&self.user) {
            day.channels.clear();
            day.history.clear();
            self.dirty = true;
        }
    }

    pub fn history(&self) -> Option<&VecDeque<Entry>> {
        self.data.users.get(&self.user).map(|day| &day.history)
    }

    pub fn channels(&self) -> Option<&HashMap<String, Summary>> {
        self.data.users.get(&self.user).map(|day| &day.channels)
    }

    pub fn seen_today(&self, login: &str) -> bool {
        self.channels().is_some_and(|channels| {
            channels
                .values()
                .any(|item| item.login == login && item.observed)
        })
    }

    pub fn last_claim(&self, login: &str) -> Option<i64> {
        self.channels()?
            .values()
            .filter(|item| item.login == login)
            .filter_map(|item| item.last_claim)
            .max()
    }

    pub fn duplicate(&self, id: &str) -> bool {
        self.data
            .users
            .get(&self.user)
            .is_some_and(|day| day.confirmed.contains(id) || day.yesterday.contains(id))
    }

    pub fn full(&self, channel: &str) -> bool {
        self.data
            .users
            .get(&self.user)
            .map_or(self.data.users.len() >= USERS, |day| {
                day.confirmed.len() >= CLAIMS
                    || (day.channels.len() >= CHANNELS && !day.channels.contains_key(channel))
            })
    }

    pub fn observe(
        &mut self,
        channel: &str,
        login: &str,
        name: &str,
        balance: Option<u64>,
        at: i64,
    ) {
        if self.unreadable || self.full(channel) {
            return;
        }
        let day = self.data.users.entry(self.user.clone()).or_default();
        let item = day.channels.entry(channel.into()).or_default();
        item.observed = true;
        item.login = login.into();
        if !name.is_empty() {
            item.name = name.into()
        }
        if balance.is_some() {
            if item.balance_day == Some(self.data.date) {
                if let Some((before, after)) = item.balance.zip(balance) {
                    item.earned = item.earned.saturating_add(after.saturating_sub(before));
                }
            }
            item.balance_day = Some(self.data.date);
            item.balance = balance;
            item.updated = Some(at);
        }
        self.dirty = true;
    }

    pub fn record(
        &mut self,
        channel: &str,
        id: String,
        at: i64,
        result: Result<Option<u64>, &str>,
    ) {
        if self.duplicate(&id) {
            return;
        }
        let Some(day) = self.data.users.get_mut(&self.user) else {
            return;
        };
        let Some(item) = day.channels.get_mut(channel) else {
            return;
        };
        if let Ok(amount) = result {
            item.last_claim = Some(at);
            day.confirmed.insert(id);
            if let Some(amount) = amount {
                item.known = Some(item.known.unwrap_or_default().saturating_add(amount));
            } else {
                item.unknown += 1
            }
        }
        day.history.push_front(Entry {
            at,
            login: item.login.clone(),
            name: item.name.clone(),
            amount: result.ok().flatten(),
            failure: result.err().map(String::from),
        });
        day.history.truncate(ENTRIES);
        self.dirty = true;
    }
}


