use casterwall_plugin::{
    call, clock, json, load, log, register, status, store, timer, Plugin, Value,
};
use std::collections::{BTreeMap, HashMap, HashSet};

struct Reply {
    index: usize,
    sender: Option<String>,
    wait: u64,
}
struct Retry {
    channel: String,
    text: String,
    reply: Option<Reply>,
}

#[derive(Default)]
struct Chat {
    channels: HashSet<String>,
    senders: HashMap<(String, String), u64>,
    rendered: HashMap<(String, String), u64>,
    retries: BTreeMap<u64, Retry>,
    serial: u64,
    greetings: Vec<Value>,
    replies: Vec<Value>,
    greeted: BTreeMap<String, String>,
    cooldowns: HashMap<(usize, String), u64>,
}

fn report(reason: &str) {
    log(match reason {
        "busy" => "chat_busy",
        "followers" => "chat_followers",
        "subscribers" => "chat_subscribers",
        "emotes" => "chat_emotes",
        "slow" => "chat_slow",
        "timeout" | "banned" | "blocked" | "suspended" => "chat_blocked",
        "permission" => "chat_permission",
        "unconfirmed" => "chat_unconfirmed",
        _ => "chat_refused",
    })
}

fn retry_delay(reply: bool, response: &Value) -> Option<u64> {
    if !reply {
        return Some(61000);
    }
    let wait = response["retry_ms"].as_u64().unwrap_or(1000);
    (wait <= 31000).then_some(wait.max(1000))
}

impl Chat {
    fn send(&mut self, channel: &str, text: String, reply: Option<Reply>, retry: bool) {
        let response = call(&json!({"op":"say","channel":channel,"text":text}));
        match response["error"].as_str() {
            None => {
                let now = clock().elapsed;
                self.rendered.retain(|_, until| now < *until);
                self.rendered
                    .insert((channel.into(), text.trim().to_lowercase()), now + 3600000);
                if let Some(reply) = reply {
                    self.cooldowns
                        .insert((reply.index, channel.into()), now + reply.wait * 1000);
                    if let Some(sender) = reply.sender {
                        self.senders.insert((channel.into(), sender), now + 60000);
                    }
                }
            }
            Some(error) => {
                report(error);
                let delay = retry_delay(reply.is_some(), &response);
                if error != "busy" || delay.is_none() {
                    if let Some(reply) = reply {
                        self.cooldowns.insert(
                            (reply.index, channel.into()),
                            clock().elapsed + reply.wait * 1000,
                        );
                    }
                } else if let Some(wait) = delay.filter(|_| retry) {
                    self.serial += 1;
                    if timer(self.serial, wait).is_ok() {
                        self.retries.insert(
                            self.serial,
                            Retry {
                                channel: channel.into(),
                                text,
                                reply,
                            },
                        );
                    }
                }
            }
        }
    }
    fn greet(&mut self, event: &Value) {
        let (Some(channel), Some(start)) = (event["login"].as_str(), event["started_at"].as_str())
        else {
            return;
        };
        if event["online"] != true || self.greeted.get(channel).is_some_and(|s| s != start) {
            self.retries.retain(|_, pending| pending.channel != channel);
        }
        if event["online"] != true
            || event["resumed"] == true
            || event["snapshot"] == true
            || start.is_empty()
            || !self.channels.contains(channel)
            || self.greeted.get(channel).is_some_and(|s| s == start)
        {
            return;
        }
        let Some(text) = self
            .greetings
            .iter()
            .filter_map(|rule| {
                let scope = rule["channel"].as_str()?;
                let message = rule["message"].as_str()?;
                (!message.trim().is_empty() && (scope == channel || scope == "*"))
                    .then_some((scope != channel, message))
            })
            .min_by_key(|(fallback, _)| *fallback)
            .map(|(_, message)| message)
        else {
            return;
        };
        self.greeted.insert(channel.into(), start.into());
        if store("greeted", &json!(self.greeted)).is_err() {
            log("greeting_store_failed");
            return;
        }
        self.send(channel, text.into(), None, true);
    }
    fn reply(&mut self, event: &Value) {
        let (Some(channel), Some(text)) = (event["channel"].as_str(), event["text"].as_str())
        else {
            return;
        };
        if !self.channels.contains(channel) || event["self"] == true || event["own_auto"] == true {
            return;
        }
        let text = text.trim().to_lowercase();
        let now = clock().elapsed;
        let sender = event["sender"]
            .as_str()
            .map(|s| (channel.to_owned(), s.to_owned()));
        self.senders.retain(|_, until| now < *until);
        self.rendered.retain(|_, until| now < *until);
        if self
            .retries
            .values()
            .any(|pending| pending.channel == channel)
            || sender
                .as_ref()
                .is_some_and(|s| self.senders.contains_key(s))
            || self.rendered.contains_key(&(channel.into(), text.clone()))
        {
            return;
        }

        for (index, rule) in self.replies.iter().enumerate() {
            if rule["channel"] != "*" && rule["channel"] != channel {
                continue;
            }
            let (Some(keyword), Some(reply)) = (rule["keyword"].as_str(), rule["reply"].as_str())
            else {
                continue;
            };
            if keyword.trim().is_empty()
                || reply.trim().is_empty()
                || !text.contains(&keyword.to_lowercase())
            {
                continue;
            }
            let key = (index, channel.to_owned());
            if self.cooldowns.get(&key).is_some_and(|until| now < *until) {
                continue;
            }
            let wait = rule["cooldown"].as_u64().unwrap_or(60).clamp(10, 86400);

            let name = event["name"]
                .as_str()
                .or_else(|| event["sender"].as_str())
                .unwrap_or_default();
            self.send(
                channel,
                reply.replace("{user}", name),
                Some(Reply {
                    index,
                    wait,
                    sender: sender.map(|(_, s)| s),
                }),
                true,
            );
            break;
        }
    }
}
impl Plugin for Chat {
    fn event(&mut self, event: &Value) {
        match event["event"].as_str() {
            Some("start") => {
                self.greeted = serde_json::from_value(load("greeted")).unwrap_or_default();
                status("ready");
            }
            Some("settings") => {
                self.retries.clear();
                let values = &event["values"];
                self.channels =
                    serde_json::from_value(values["channels"].clone()).unwrap_or_default();
                self.greetings =
                    serde_json::from_value(values["greetings"].clone()).unwrap_or_default();
                let replies: Vec<Value> =
                    serde_json::from_value(values["replies"].clone()).unwrap_or_default();
                self.cooldowns.retain(|(i, c), _| {
                    self.channels.contains(c) && self.replies.get(*i) == replies.get(*i)
                });
                self.replies = replies;
            }
            Some("live") => self.greet(event),
            Some("chat") => self.reply(event),
            Some("said") => {
                if let Some(error) = event["error"].as_str() {
                    report(error)
                }
            }
            Some("timer") => {
                if let Some(Retry {
                    channel,
                    text,
                    reply,
                }) = event["id"].as_u64().and_then(|id| self.retries.remove(&id))
                {
                    if self.channels.contains(&channel) {
                        self.send(&channel, text, reply, false);
                    }
                }
            }
            Some("session_end") => {
                self.cooldowns.clear();
                self.senders.clear();
                self.rendered.clear();
                self.retries.clear();
            }
            _ => {}
        }
    }
}
register!(Chat);


