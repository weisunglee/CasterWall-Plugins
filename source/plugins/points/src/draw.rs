use crate::{
    miner::{Phase, View},
    msg,
};
use casterwall_plugin::{json, Catalog, Value};

pub struct Scene<'a> {
    pub catalog: &'a Catalog,
    pub view: &'a View,
    pub channels: &'a [String],
    pub accruing: &'a [String],
    pub patrol: bool,
    pub rotation: bool,
    pub fixed: bool,
    pub offset: i32,
}

pub fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn amount(value: Option<u64>) -> String {
    value.map_or("—".into(), count)
}

pub fn time(at: i64, offset: i32) -> String {
    let local = at.div_euclid(1000) + i64::from(offset) * 60;
    let (days, second) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

fn channel_item(login: &str, name: &str, value: &str) -> Value {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(login) {
        json!({"title": login, "value": value})
    } else {
        json!({"title": name, "note": format!("@{login}"), "value": value})
    }
}

impl Scene<'_> {
    fn tr<'a>(&'a self, text: &'a str) -> &'a str {
        self.catalog.tr(text)
    }

    fn status(&self, status: &str) -> String {
        self.tr(if status.is_empty() {
            msg("preparing")
        } else {
            status
        })
        .to_owned()
    }

    pub fn line(&self) -> &str {
        self.tr(match self.view.phase {
            Phase::Off => msg("Sign in to Twitch from the stream wall first."),
            Phase::Unlinked => msg("Channel points are not linked"),
            Phase::Credentials => self.view.message,
            Phase::Linking => msg("Linking channel points…"),
            Phase::Code => msg("Enter the code at twitch.tv/activate"),
            Phase::Active => msg("Channel points linked"),
        })
    }

    pub fn tiles(&self) -> Value {
        if self.view.phase != Phase::Active {
            return json!({});
        }
        self.channels
            .iter()
            .map(|login| {
                let selected = self.accruing.contains(login);
                let earning = self.view.accrual.get(login);
                let channel = self.view.channels.get(login);
                let balance = channel.and_then(|channel| channel.balance);
                let credited = channel.is_some_and(|channel| channel.credited);
                let mut details = Vec::new();
                if selected {
                    details.push(self.catalog.fmt(
                        "Channel points accrual: {a}",
                        &[&self.status(earning.map_or("", |earning| earning.status))],
                    ));
                }
                if let Some(balance) = balance {
                    details.push(self.catalog.fmt(
                        "Channel points {a}. {b}",
                        &[
                            &count(balance),
                            &self.tr(if credited {
                                msg("Balance increase confirmed")
                            } else {
                                msg("Checking for claimable rewards. Balance increase not yet confirmed")
                            }),
                        ],
                    ));
                } else if selected {
                    details.push(self.tr("Balance unknown").to_owned());
                }
                let debug = match earning {
                    Some(earning) => self.catalog.fmt(
                        "Points accrual {a} · segments {b} · reports {c}",
                        &[
                            &self.status(earning.status),
                            &earning.segments,
                            &earning.reports,
                        ],
                    ),
                    None => self.tr("Points accrual is off for this channel").to_owned(),
                };
                let mut tile = json!({"mark": selected, "details": details, "debug": [debug]});
                if let Some(balance) = balance {
                    tile["count"] = json!({"text": count(balance), "strong": credited});
                }
                if !self.patrol && !self.rotation {
                    tile["action"] = json!({
                        "label": self.tr(if selected {
                            msg("Stop accruing channel points")
                        } else {
                            msg("Accrue channel points")
                        }),
                        "pressed": selected,
                    });
                }
                (login.clone(), tile)
            })
            .collect()
    }

    fn text(&self, text: &str, tone: &str) -> Value {
        json!({"type":"text","text":self.tr(text),"tone":tone})
    }

    fn button(&self, id: &str, label: &str) -> Value {
        json!({"type":"button","id":id,"label":self.tr(label)})
    }

    fn accruing(&self, plain: bool) -> Vec<Value> {
        let view = self.view;
        let mut logins: Vec<&String> = view.accrual.keys().collect();
        logins.sort_unstable();
        logins
            .into_iter()
            .map(|login| {
                let track = view.channels.get(login);
                let summary = view
                    .summaries
                    .iter()
                    .find(
                        |(id, item)| match track.filter(|track| !track.id.is_empty()) {
                            Some(track) => **id == track.id,
                            None => item.login == *login,
                        },
                    )
                    .map(|(_, item)| item);
                let name = track
                    .map(|track| track.name.as_str())
                    .filter(|name| !name.is_empty())
                    .or(summary
                        .map(|item| item.name.as_str())
                        .filter(|name| !name.is_empty()))
                    .unwrap_or(login);
                let balance = track
                    .and_then(|track| track.balance)
                    .or(summary.and_then(|item| item.balance));
                let claimed = match summary {
                    None => "—".to_owned(),
                    Some(item) if item.unknown == 0 => amount(item.known),
                    Some(item) => match item.known {
                        None => self
                            .catalog
                            .fmt("{a} without points", &[&count(item.unknown.into())]),
                        Some(known) => self.catalog.fmt(
                            "{a} known, {b} without points",
                            &[&count(known), &count(item.unknown.into())],
                        ),
                    },
                };
                let metrics = [
                    (
                        self.tr("Gained today"),
                        amount(summary.map(|item| item.earned)),
                    ),
                    (self.tr("Rewards claimed today"), claimed),
                    (self.tr("Current balance"), amount(balance)),
                ];
                let mut item = channel_item(login, name, &self.status(view.accrual[login].status));
                if plain {
                    item["detail"] = json!(metrics
                        .iter()
                        .map(|(label, value)| format!("{label} {value}"))
                        .collect::<Vec<_>>()
                        .join(" · "));
                } else {
                    item["metrics"] =
                        json!(metrics.map(|(label, value)| json!({"label":label, "value":value})));
                }
                item
            })
            .collect()
    }

    fn history(&self, plain: bool) -> Vec<Value> {
        self.view
            .history
            .iter()
            .map(|entry| {
                let value = match (&entry.failure, entry.amount) {
                    (Some(failure), _) => self.tr(failure).to_owned(),
                    (None, Some(amount)) => format!("+{}", count(amount)),
                    (None, None) => self.tr("Points not provided").to_owned(),
                };
                let time = time(entry.at, self.offset);
                let (tone, detail) = if entry.failure.is_some() {
                    ("alert", self.tr("Claim unconfirmed"))
                } else {
                    ("positive", self.tr("Claimed"))
                };
                let mut item = channel_item(&entry.login, &entry.name, &value);
                if plain {
                    item["detail"] = json!(format!("{time} · {detail}"));
                } else {
                    item["time"] = json!(time);
                    item["tone"] = json!(tone);
                    item["detail"] = json!(detail);
                }
                item
            })
            .collect()
    }

    pub fn panel(&self, plain: bool) -> Value {
        let view = self.view;
        let mut rows = Vec::new();
        match view.phase {
            Phase::Off => rows.push(self.text(
                msg("Sign in to Twitch from the stream wall first."),
                "muted",
            )),
            Phase::Unlinked => {
                rows.push(self.text(msg("Channel points are not linked"), "muted"));
                rows.push(self.button("link", msg("Link channel points")));
            }
            Phase::Credentials => rows.push(self.button("retry", msg("Try again"))),
            Phase::Linking => rows.push(self.text(
                if view.message.is_empty() {
                    msg("Linking channel points…")
                } else {
                    view.message
                },
                "plain",
            )),
            Phase::Code => {
                rows.push(self.text(msg("Enter the code at twitch.tv/activate"), "plain"));
                let code: String = view.code.chars().take(64).collect();
                if !code.is_empty() {
                    rows.push(json!({"type":"code","text":code}));
                }
                rows.push(self.button("cancel", msg("Cancel linking")));
            }
            Phase::Active => {
                rows.push(self.text(msg("Channel points linked"), "plain"));
                rows.push(self.button("unlink", msg("Unlink")));
                if view.message == crate::miner::UNAVAILABLE {
                    rows.push(self.button("retry", msg("Try again")));
                }
            }
        }
        if !view.message.is_empty() && view.phase != Phase::Linking {
            rows.push(self.text(view.message, "plain"));
        }
        let kept = !view.history.is_empty() || !view.summaries.is_empty() || view.storage_error;
        if view.phase == Phase::Active || (view.phase == Phase::Unlinked && kept) {
            if view.storage_error {
                rows.push(self.text(
                    msg("Could not read or write local history. Today's totals may be incomplete."),
                    "alert",
                ));
            }
            if view.phase == Phase::Active {
                if self.rotation {
                    rows.push(self.text(msg("Only two playing channels can accrue and claim at once. Each gives up its place after a confirmed claim or ten minutes without one if another channel is waiting. During Patrol, only playing channels from the manual layout qualify, including background playback."), "muted"));
                } else if self.fixed {
                    rows.push(self.text(msg("Patrol keeps the channels selected before it started. Only playing channels accrue, even in the background. Rewards are claimed only on the visible wall."), "muted"));
                }
                let mut channels = json!({
                    "type": "list",
                    "title": self.tr("Accruing channels"),
                    "empty": self.tr("No channel with accrual enabled is on the wall right now."),
                    "items": self.accruing(plain),
                });
                if !plain {
                    channels["collapsible"] = json!(false);
                    channels["presentation"] = json!("summary");
                }
                rows.push(channels);
            }
            let mut history = json!({
                "type": "list",
                "title": self.tr("Claim history"),
                "empty": self.tr("No claims yet today."),
                "search": true,
                "items": self.history(plain),
            });
            if !plain {
                history["collapsible"] = json!(false);
                history["presentation"] = json!("record");
            }
            rows.push(history);
            rows.push(self.text(
                msg("Local time. Only today's latest 100 claim results are kept. Balance changes are not counted as claimed points."),
                "muted",
            ));
            rows.push(json!({
                "type": "button",
                "id": "clear",
                "label": self.tr("Clear history"),
                "confirm": self.tr("Clear today's details, totals and balance cache for this account?"),
            }));
        }
        Value::Array(rows)
    }
}


