use base64::{engine::general_purpose::STANDARD, Engine};
use casterwall_plugin::{
    call, close, json, log, panel, register, send, socket, status, timer, wall, Catalog, Plugin,
    Value,
};
use sha2::{Digest, Sha256};

const CATALOGS: [(&str, &str); 1] = [("zh-TW", include_str!("../locales/zh-TW.json"))];
const REWARDS: [(&str, &str); 10] = [
    ("slots", "Show slot numbers"),
    ("unzoom", "Restore layout"),
    ("add", "Add channel"),
    ("remove", "Remove stream"),
    ("zoom", "Enlarge slot"),
    ("larger", "Larger slot"),
    ("swap", "Swap slots"),
    ("layout", "Switch layout"),
    ("volume", "Set volume"),
    ("focus", "Focus slot"),
];
const RETRY: u64 = 5_000;
const SLOTS: u16 = 512;
const HANDSHAKE: u64 = 8_000;
const HEARTBEAT: u64 = 30_000;

#[derive(Clone, Debug, PartialEq)]
enum Signal {
    Rejected(&'static str),
    Slots,
    Add { login: String, slot: Option<u16> },
    Remove { slot: u16 },
    Layout { number: u8 },
    Volume { slot: u16, percent: u8 },
    Zoom { slot: u16 },
    Larger { slot: u16 },
    Restore,
    Focus { slot: u16 },
    Swap { from: u16, to: u16 },
}

impl Signal {
    fn command(&self) -> Option<Value> {
        Some(match self {
            Self::Rejected(_) => return None,
            Self::Slots => json!({"kind":"badges"}),
            Self::Add { login, slot } => json!({"kind":"add","login":login,"slot":slot}),
            Self::Remove { slot } => json!({"kind":"remove","slot":slot}),
            Self::Layout { number } => json!({"kind":"layout","number":number}),
            Self::Volume { slot, percent } => {
                json!({"kind":"volume","slot":slot,"percent":percent})
            }
            Self::Zoom { slot } => json!({"kind":"zoom","slot":slot,"fill":true}),
            Self::Larger { slot } => json!({"kind":"larger","slot":slot}),
            Self::Restore => json!({"kind":"restore"}),
            Self::Focus { slot } => json!({"kind":"focus","slot":slot}),
            Self::Swap { from, to } => json!({"kind":"swap","from":from,"to":to}),
        })
    }
}

#[derive(Default)]
struct Rewards(Vec<(&'static str, Vec<String>)>);

impl Rewards {
    fn new(values: &Value) -> Self {
        let catalogs: Vec<Value> = CATALOGS
            .iter()
            .filter_map(|(_, text)| text.parse().ok())
            .collect();
        let mut custom = Vec::new();
        let mut built_in = Vec::new();
        for (key, source) in REWARDS {
            let name = values[key].as_str().unwrap_or(source).trim().to_lowercase();
            if name.is_empty() {
                continue;
            }
            let names: Vec<String> = catalogs
                .iter()
                .filter_map(|catalog| catalog[source].as_str())
                .chain([source])
                .map(|title| title.trim().to_lowercase())
                .collect();
            if names.contains(&name) {
                built_in.push((key, names));
            } else {
                custom.push((key, vec![name]));
            }
        }
        custom.extend(built_in);
        Self(custom)
    }

    fn find(&self, title: &str) -> Option<&'static str> {
        self.0
            .iter()
            .find(|(_, names)| names.iter().any(|name| name == title))
            .map(|(key, _)| *key)
    }
}

fn number<T: std::str::FromStr + PartialOrd>(
    word: &str,
    range: std::ops::RangeInclusive<T>,
) -> Option<T> {
    let digits = word
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            c => c,
        })
        .collect::<String>();
    digits
        .parse()
        .ok()
        .filter(|value: &T| range.contains(value))
}

fn login(word: &str) -> Option<String> {
    let word = word.to_lowercase();
    let name = ["https://www.twitch.tv/", "https://twitch.tv/", "twitch.tv/"]
        .iter()
        .find_map(|prefix| word.strip_prefix(prefix))
        .unwrap_or(&word);
    let name = name.strip_prefix('@').unwrap_or(name).trim_end_matches('/');
    ((1..=25).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
    .then(|| name.into())
}

fn answer(password: &str, salt: &str, challenge: &str) -> String {
    let secret = STANDARD.encode(Sha256::digest(format!("{password}{salt}")));
    STANDARD.encode(Sha256::digest(format!("{secret}{challenge}")))
}

fn parse(reward: &str, input: &str) -> Option<Signal> {
    let words = input.split_whitespace().collect::<Vec<_>>();
    match (reward, words.as_slice()) {
        ("slots", _) => Some(Signal::Slots),
        ("unzoom", _) => Some(Signal::Restore),
        ("add", [name]) => Some(Signal::Add {
            login: login(name)?,
            slot: None,
        }),
        ("add", [name, slot]) => Some(Signal::Add {
            login: login(name)?,
            slot: Some(number(slot, 1..=SLOTS)?),
        }),
        ("remove", [slot]) => Some(Signal::Remove {
            slot: number(slot, 1..=SLOTS)?,
        }),
        ("zoom", [slot]) => Some(Signal::Zoom {
            slot: number(slot, 1..=SLOTS)?,
        }),
        ("larger", [slot]) if !slot.starts_with('+') => Some(Signal::Larger {
            slot: number(slot, 1..=SLOTS)?,
        }),
        ("swap", [from, to]) => {
            let from = number(from, 1..=SLOTS)?;
            let to = number(to, 1..=SLOTS)?;
            (from != to).then_some(Signal::Swap { from, to })
        }
        ("layout", [layout]) => Some(Signal::Layout {
            number: number(layout, 1..=13)?,
        }),
        ("volume", [slot, percent]) => Some(Signal::Volume {
            slot: number(slot, 1..=SLOTS)?,
            percent: number(percent.trim_end_matches(['%', '％']), 0..=100)?,
        }),
        ("focus", [slot])
            if slot
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '０'..='９')) =>
        {
            Some(Signal::Focus {
                slot: number(slot, 1..=SLOTS)?,
            })
        }
        _ => None,
    }
}

fn command(rewards: &Rewards, message: &Value) -> Option<Signal> {
    if message["event"]["source"] != "Twitch" || message["event"]["type"] != "RewardRedemption" {
        return None;
    }
    let data = &message["data"];
    let title = data["reward"]["title"]
        .as_str()
        .or(data["title"].as_str())
        .or(data["rewardTitle"].as_str())
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let input = ["user_input", "userInput"]
        .into_iter()
        .filter_map(|key| data[key].as_str())
        .map(str::trim)
        .find(|text| !text.is_empty())
        .unwrap_or_default();
    let Some(reward) = rewards.find(&title) else {
        return Some(Signal::Rejected("unmatched_reward"));
    };
    let reason = if input.is_empty() {
        "missing_input"
    } else {
        "invalid_input"
    };
    Some(parse(reward, input).unwrap_or(Signal::Rejected(reason)))
}

fn subscription() -> Value {
    json!({"request":"Subscribe","id":"subscribe","events":{"Twitch":["RewardRedemption"]}})
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Opening,
    Hello,
    Authenticating,
    Subscribing,
    Ready,
    Closing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wake {
    Retry,
    Handshake,
    Probe,
    ProbeDeadline,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Points {
    #[default]
    Waiting,
    Checking,
    Connected,
    Disconnected,
    Unknown,
}

#[derive(Default)]
struct Bot {
    words: Catalog,
    link: Option<(bool, u16, String)>,
    rewards: Rewards,
    attempt: u64,
    phase: Phase,
    settings_changed: bool,
    preserve_failure: bool,
    established: bool,
    successful_probe: bool,
    retry_delay: u64,
    serial: u64,
    wake: Option<(u64, Wake)>,
    probe: Option<String>,
    points: Points,
}

impl Bot {
    fn configure(&mut self, values: &Value) {
        self.rewards = Rewards::new(values);
        let link = (
            values["enabled"].as_bool().unwrap_or(true),
            values["port"]
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port != 0)
                .unwrap_or(8080),
            values["password"].as_str().unwrap_or_default().to_owned(),
        );
        if self.link.as_ref() == Some(&link) {
            return;
        }
        let reason = if !link.0 {
            "INFO closing WebSocket: connection_disabled"
        } else {
            "INFO closing WebSocket: connection_settings_changed"
        };
        self.link = Some(link);
        self.retry_delay = RETRY;
        self.wake = None;
        self.show_points(Points::Waiting);
        if self.phase == Phase::Idle {
            self.connect();
        } else {
            self.settings_changed = true;
            log(reason);
            self.close();
        }
    }

    fn connect(&mut self) {
        let Some((enabled, port, _)) = &self.link else {
            return;
        };
        if !enabled {
            status(self.words.tr("Off"));
            log("INFO connection disabled");
            return;
        }
        self.preserve_failure = false;
        self.established = false;
        self.successful_probe = false;
        self.attempt += 1;
        if socket(self.attempt, &format!("ws://127.0.0.1:{port}/")).is_ok() {
            self.phase = Phase::Opening;
            status(if self.retry_delay > RETRY {
                self.words.tr("Reconnecting")
            } else {
                self.words.tr("Connecting")
            });
            log("INFO opening WebSocket");
        } else {
            status(self.words.tr("Not reachable"));
            log("WARN WebSocket open request refused by host");
            self.retry();
        }
    }

    fn schedule(&mut self, wake: Wake, delay: u64) {
        self.serial += 1;
        let id = self.serial;
        let answer = call(&json!({"op":"timer","id":id,"ms":delay,"replace":true}));
        if answer["error"].is_string() {
            log("WARN replaceable timer refused; using ordinary timer");
            if timer(id, delay).is_err() {
                log("ERROR unable to schedule connection timer");
                self.close();
                return;
            }
        }
        self.wake = Some((id, wake));
    }

    fn retry(&mut self) {
        let delay = self.retry_delay;
        self.retry_delay = (delay * 2).min(60_000);
        self.schedule(Wake::Retry, delay);
    }

    fn timed(&mut self, id: u64) {
        let Some((expected, wake)) = self.wake else {
            return;
        };
        if id != expected {
            return;
        }
        self.wake = None;
        match wake {
            Wake::Retry => {
                log("INFO retrying WebSocket connection");
                self.connect();
            }
            Wake::Handshake => {
                log("WARN WebSocket handshake timed out");
                self.close();
            }
            Wake::Probe => {
                let probe = format!("broadcaster-{id}");
                self.probe = Some(probe.clone());
                if self.send_request(&json!({"request":"GetBroadcaster","id":probe})) {
                    self.schedule(Wake::ProbeDeadline, HANDSHAKE);
                }
            }
            Wake::ProbeDeadline => {
                log("WARN broadcaster probe timed out");
                self.close();
            }
        }
    }

    fn close(&mut self) {
        self.wake = None;
        self.probe = None;
        if !matches!(self.phase, Phase::Idle | Phase::Closing) {
            self.phase = Phase::Closing;
            let _ = close(self.attempt);
        }
    }

    fn socket(&mut self, event: &Value) {
        if event["id"].as_u64() != Some(self.attempt) || self.phase == Phase::Idle {
            return;
        }
        if event["state"] == "closed" {
            let reason = match event["reason"].as_str() {
                Some("connection_refused") => "connection_refused",
                Some("connect_timeout") => "connect_timeout",
                Some("connect_failed") => "connect_failed",
                Some("local_close") => "local_close",
                Some("peer_closed") => "peer_closed",
                Some("end_of_stream") => "end_of_stream",
                Some("read_failed") => "read_failed",
                Some("write_failed") => "write_failed",
                Some("write_timeout") => "write_timeout",
                _ => "unknown_transport_failure",
            };
            let level = if reason == "local_close" {
                "INFO"
            } else {
                "WARN"
            };
            log(&format!("{level} WebSocket closed: {reason}"));
            self.phase = Phase::Idle;
            self.wake = None;
            self.probe = None;
            self.show_points(Points::Waiting);
            if std::mem::take(&mut self.settings_changed) {
                self.connect();
                return;
            }
            if self.established {
                status(self.words.tr("Reconnecting"));
            } else if !self.preserve_failure {
                status(self.words.tr("Not reachable"));
            }
            self.retry();
        } else if event["state"] == "open" && self.phase == Phase::Opening {
            log("INFO WebSocket opened");
            self.phase = Phase::Hello;
            self.schedule(Wake::Handshake, HANDSHAKE);
        } else if let Some(text) = event["text"].as_str() {
            self.message(text);
        }
    }

    fn send_request(&mut self, request: &Value) -> bool {
        if send(self.attempt, &request.to_string()).is_ok() {
            return true;
        }
        log("WARN WebSocket request could not be sent");
        self.close();
        false
    }

    fn refuse(&mut self, reason: &str) {
        self.preserve_failure = true;
        log(reason);
        self.close();
    }

    fn subscribe(&mut self) {
        self.phase = Phase::Subscribing;
        log("INFO requesting redemption subscription");
        self.send_request(&subscription());
    }

    fn show_points(&mut self, points: Points) {
        if self.points == points && points != Points::Waiting {
            return;
        }
        if points != self.points {
            log(match points {
                Points::Waiting => "INFO points sync waiting for subscription",
                Points::Checking => "INFO checking broadcaster connection",
                Points::Connected => "INFO broadcaster probe reports Twitch connected",
                Points::Disconnected => "WARN broadcaster probe reports Twitch disconnected",
                Points::Unknown => "WARN broadcaster probe did not report Twitch connection state",
            });
        }
        self.points = points;
        let (value, tone) = match points {
            Points::Waiting => (
                self.words
                    .tr("Points sync: waiting for Streamer.bot subscription"),
                "muted",
            ),
            Points::Checking => (
                self.words.tr("Points sync: checking Twitch connection"),
                "muted",
            ),
            Points::Connected => (
                self.words
                    .tr("Points sync: Twitch connected in Streamer.bot"),
                "plain",
            ),
            Points::Disconnected => (
                self.words
                    .tr("Points sync: Twitch disconnected in Streamer.bot"),
                "alert",
            ),
            Points::Unknown => (
                self.words
                    .tr("Points sync: Twitch connection status unavailable"),
                "alert",
            ),
        };
        let _ = panel(&json!([{"type":"text","text":value,"tone":tone}]));
    }

    fn message(&mut self, text: &str) {
        let Ok(message) = text.parse::<Value>() else {
            return;
        };
        match self.phase {
            Phase::Hello if message["request"] == "Hello" => {
                let challenge = &message["authentication"];
                let password = self.link.as_ref().map_or("", |link| link.2.as_str());
                match (challenge["salt"].as_str(), challenge["challenge"].as_str()) {
                    (Some(salt), Some(challenge)) if !password.is_empty() => {
                        let authentication = answer(password, salt, challenge);
                        self.phase = Phase::Authenticating;
                        log("INFO requesting WebSocket authentication");
                        self.send_request(&json!({
                            "request":"Authenticate","id":"authenticate","authentication":authentication
                        }));
                    }
                    _ if challenge.is_null() => self.subscribe(),
                    _ => {
                        status(self.words.tr("Authentication failed"));
                        self.refuse("WARN authentication challenge or password missing");
                    }
                }
            }
            Phase::Authenticating if message["id"] == "authenticate" => {
                if message["status"] == "ok" {
                    log("INFO WebSocket authentication accepted");
                    self.subscribe();
                } else {
                    status(self.words.tr("Authentication failed"));
                    self.refuse("WARN WebSocket authentication rejected");
                }
            }
            Phase::Subscribing if message["id"] == "subscribe" => {
                let missing = !message["events"].is_null()
                    && !message["events"]["Twitch"]
                        .as_array()
                        .is_some_and(|events| {
                            events.iter().any(|event| event == "RewardRedemption")
                        });
                if message["status"] != "ok" || missing {
                    status(self.words.tr("Subscription failed"));
                    self.refuse("WARN redemption subscription rejected");
                } else {
                    self.phase = Phase::Ready;
                    self.established = true;
                    status(self.words.tr("Connected"));
                    log("INFO redemption subscription confirmed");
                    self.show_points(Points::Checking);
                    self.schedule(Wake::Probe, 1_000);
                }
            }
            Phase::Ready => {
                if self.probe.as_deref().is_some_and(|id| message["id"] == id) {
                    self.probe = None;
                    let points = if message["status"] != "ok" {
                        Points::Unknown
                    } else if let Some(connected) = message["connected"].as_array() {
                        if connected.iter().any(|platform| platform == "twitch") {
                            Points::Connected
                        } else {
                            Points::Disconnected
                        }
                    } else {
                        Points::Unknown
                    };
                    self.show_points(points);
                    if std::mem::replace(&mut self.successful_probe, true) {
                        self.retry_delay = RETRY;
                    }
                    self.schedule(Wake::Probe, HEARTBEAT);
                } else if let Some(found) = command(&self.rewards, &message) {
                    self.act(found);
                }
            }
            _ => {}
        }
    }

    fn act(&self, signal: Signal) {
        let words = &self.words;
        let mut reason = match &signal {
            Signal::Rejected("missing_input") => {
                Some(words.tr("the last redemption had no viewer input"))
            }
            Signal::Rejected("invalid_input") => {
                Some(words.tr("the last redemption had input that is not valid"))
            }
            Signal::Rejected(_) => Some(words.tr("the last redemption matched no reward title")),
            _ => None,
        };
        if let Signal::Rejected(code) = &signal {
            log(&format!("WARN redemption skipped: {code}"));
        }
        if let Some(command) = signal.command() {
            if let Err(error) = wall(&command) {
                let (message, explanation) = match error.as_str() {
                    "locked" if command["kind"] == "layout" => (
                        "WARN wall command rejected",
                        words.tr("the layout is locked"),
                    ),
                    "full" => ("WARN wall command rejected", words.tr("the wall is full")),
                    "locked" => (
                        "WARN wall command rejected: locked slot",
                        words.tr("a slot is locked"),
                    ),
                    "unavailable" => (
                        "WARN wall command rejected: unavailable",
                        words.tr("the requested slot or wall is unavailable"),
                    ),
                    "wait" | "busy" => (
                        "WARN wall busy: command not applied",
                        words.tr("the wall is busy. Try again later"),
                    ),
                    "rejected" => (
                        "WARN swap rejected before publication",
                        words.tr("the swap could not be saved"),
                    ),
                    "uncertain" => (
                        "WARN swap persistence uncertain: check the layout before retrying",
                        words.tr("swap may have applied. Check the layout before retrying"),
                    ),
                    _ => (
                        "WARN wall command rejected",
                        words.tr("the wall command failed"),
                    ),
                };
                log(message);
                reason = Some(explanation);
            }
        }
        match reason {
            Some(reason) => status(&words.fmt("Connected · {a}", &[&reason])),
            None => status(words.tr("Connected")),
        }
    }
}

impl Plugin for Bot {
    fn event(&mut self, event: &Value) {
        match event["event"].as_str() {
            Some("start") => {
                self.words = Catalog::pick(event["locale"].as_str().unwrap_or_default(), &CATALOGS);
            }
            Some("settings") => self.configure(&event["values"]),
            Some("timer") => self.timed(event["id"].as_u64().unwrap_or(u64::MAX)),
            Some("socket") => self.socket(event),
            _ => {}
        }
    }
}

register!(Bot);


