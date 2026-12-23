use casterwall_plugin::{
    clock, json, load, log, panel, register, status, store, supports, timer, wall, Catalog, Plugin,
    Value,
};
use std::collections::{BTreeMap, HashSet, VecDeque};

#[derive(Default)]
struct Join {
    catalog: Catalog,
    chosen: HashSet<String>,
    remove: bool,
    patrol: bool,
    slots: Vec<Value>,
    owned: BTreeMap<String, Value>,
    online: BTreeMap<String, Value>,
    live_ready: bool,
    wall_ready: bool,
    placement_revision: u64,
    expects_ready: bool,
    snapshot_pending: bool,
    reported: HashSet<String>,
    released: BTreeMap<String, String>,
    removing: bool,
    queue: VecDeque<(Value, bool)>,
    pending: Option<(Value, bool)>,
    serial: u64,
    backing_off: bool,
}

fn local(start: &str) -> String {
    let Some(time) = start.get(11..16) else {
        return String::new();
    };
    let Some((h, m)) = time.split_once(':') else {
        return String::new();
    };
    let (Ok(h), Ok(m)) = (h.parse::<i32>(), m.parse::<i32>()) else {
        return String::new();
    };
    let minutes = (h * 60 + m + clock().offset).rem_euclid(1440);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn position(slots: &[Value], login: &str, place: &Value) -> Option<usize> {
    slots.iter().position(|slot| {
        slot["login"] == login
            && slot["wall"] == place["wall"]
            && slot["position"] == place["position"]
    })
}

impl Join {
    fn save(&self) {
        if store("placed", &json!([self.owned, self.released])).is_err() {
            log("placement_store_failed")
        }
    }
    fn draw(&self) {
        let items: Vec<_> = self
            .owned
            .iter()
            .map(|(login, place)| {
                let name = place["name"].as_str().unwrap_or(login);
                let title = if name.eq_ignore_ascii_case(login) {
                    name.to_owned()
                } else {
                    format!("{name} ({login})")
                };
                let value = local(place["started_at"].as_str().unwrap_or_default());
                let value = self.catalog.fmt("Live since {a}", &[&value]);
                json!({"title":title,"value":value})
            })
            .collect();
        let title = self
            .catalog
            .fmt("Added by this plugin · {a}", &[&items.len()]);
        let empty = self.catalog.tr("No channels added yet.");
        let _ = panel(
            &json!([{"type":"list","title":title,"items":items,"empty":empty,"collapsible":false}]),
        );
    }
    fn backoff(&mut self, candidate: (Value, bool)) {
        self.serial += 1;
        if timer(self.serial, 500).is_ok() {
            self.queue.push_front(candidate);
            self.backing_off = true;
        } else {
            log("join_unconfirmed");
        }
    }
    fn advance(&mut self) {
        while self.wall_ready
            && !self.patrol
            && !self.removing
            && self.pending.is_none()
            && !self.backing_off
        {
            let Some((stream, retried)) = self.queue.pop_front() else {
                break;
            };
            let Some(login) = stream["login"].as_str() else {
                continue;
            };
            if !self.chosen.contains(login)
                || self.online.get(login) != Some(&stream)
                || self.released.contains_key(login)
                || self.owned.contains_key(login)
                || self.slots.iter().any(|s| s["login"] == login)
            {
                continue;
            }
            let result = wall(&json!({"kind":"add","login":login,"grow":true}));
            match result.as_ref().err().map(String::as_str) {
                Some("busy") => {
                    self.backoff((stream, retried));
                    continue;
                }
                Some("wait") => {
                    self.wall_ready = false;
                    self.queue.push_front((stream, retried));
                    return;
                }
                Some("full" | "duplicate") if retried => {}
                Some("duplicate") => continue,
                Some(_) => {
                    if self.reported.insert(login.into()) {
                        log("join_full");
                    }
                    continue;
                }
                None => {}
            }
            self.reported.remove(login);
            self.serial += 1;
            self.pending = Some((stream, retried));
            if timer(self.serial, 12000).is_err() {
                log("join_unconfirmed")
            }
        }
    }
    fn offline(&self, login: &str) -> bool {
        if !self.wall_ready || !self.remove || self.patrol {
            return false;
        }
        let Some(place) = self.owned.get(login) else {
            return false;
        };
        if let Some(i) = position(&self.slots, login, place) {
            if self.slots[i]["locked"] == false {
                if wall(&json!({"kind":"remove","slot":i+1,"expected":login})).is_ok() {
                    return true;
                }
                log("remove_refused")
            }
        }
        false
    }
    fn reconcile(&mut self, catch_up: bool) {
        if !self.wall_ready || self.patrol {
            return;
        }
        let before = self.owned.len();
        self.owned.retain(|login, place| {
            let replaced = self.slots.iter().any(|slot| {
                slot["wall"] == place["wall"]
                    && slot["position"] == place["position"]
                    && slot["login"] != *login
            });
            if replaced && (self.online.contains_key(login) || !self.live_ready) {
                if let Some(start) = place["started_at"].as_str() {
                    self.released.insert(login.clone(), start.into());
                }
            }
            !replaced
        });
        if self.owned.len() != before {
            self.save();
        }
        if self.live_ready {
            self.removing = false;
            for channel in self.owned.keys().filter(|c| !self.online.contains_key(*c)) {
                self.removing |= self.offline(channel);
            }
            if !catch_up && !self.snapshot_pending {
                return;
            }
            self.snapshot_pending = false;
            self.queue = self
                .online
                .iter()
                .filter(|(login, _)| self.chosen.contains(*login))
                .map(|(_, stream)| (stream.clone(), false))
                .collect();
        }
    }
}

impl Plugin for Join {
    fn event(&mut self, e: &Value) {
        let login = e["login"].as_str().unwrap_or_default();
        match e["event"].as_str() {
            Some("start") => {
                self.expects_ready = supports(e, "wall_ready");
                self.catalog = Catalog::pick(
                    e["locale"].as_str().unwrap_or_default(),
                    &[("zh-TW", include_str!("../locales/zh-TW.json"))],
                );
                let saved = load("placed");
                if saved.is_array() {
                    (self.owned, self.released) = serde_json::from_value(saved).unwrap_or_default();
                } else {
                    self.owned = serde_json::from_value(saved).unwrap_or_default();
                }
                status("ready");
                return;
            }
            Some("settings") => {
                let v = &e["values"];
                self.remove = v["remove"] != false;
                self.chosen = serde_json::from_value(v["channels"].clone()).unwrap_or_default();
            }
            Some("session_end") => {
                self.owned.clear();
                self.online.clear();
                self.live_ready = false;
                self.snapshot_pending = false;
                self.reported.clear();
                self.backing_off = false;
                self.removing = false;
                self.pending = None;
                self.queue.clear();
                self.save();
            }
            Some("wall") => {
                let revision = e["placementRevision"].as_u64().unwrap_or_default();
                if revision < self.placement_revision {
                    return;
                }
                self.placement_revision = revision;
                self.wall_ready =
                    e["ready"].as_bool().unwrap_or(!self.expects_ready) && e["slots"].is_array();
                if e["patrol"] == true {
                    self.patrol = true;
                    self.queue.clear();
                    return;
                }
                if !self.wall_ready {
                    return;
                }
                let Some(slots) = e["slots"].as_array() else {
                    return;
                };
                let ended_patrol = std::mem::take(&mut self.patrol);
                self.slots.clone_from(slots);
                self.reconcile(ended_patrol);
            }
            Some("live") => {
                self.reported.remove(login);
                if e["online"] == true {
                    if self
                        .released
                        .get(login)
                        .is_some_and(|start| e["started_at"] != *start)
                    {
                        self.released.remove(login);
                        self.save();
                    }
                    self.online.insert(login.into(), e.clone());
                    if !self.chosen.contains(login) && !self.owned.contains_key(login) {
                        return;
                    }
                    if let Some(place) = self.owned.get_mut(login) {
                        place["name"] = e["name"].clone();
                        place["started_at"] = e["started_at"].clone();
                        self.save();
                    } else if e["snapshot"] != true && !self.patrol && self.chosen.contains(login) {
                        self.queue.push_back((e.clone(), false));
                    }
                } else {
                    self.online.remove(login);
                    if self.wall_ready
                        && !self.patrol
                        && self
                            .owned
                            .get(login)
                            .is_some_and(|p| position(&self.slots, login, p).is_none())
                    {
                        self.owned.remove(login);
                        self.save();
                    } else {
                        self.offline(login);
                    }
                }
            }
            Some("live_ready") => {
                self.live_ready = true;
                self.snapshot_pending = true;
                self.reconcile(false);
            }
            Some("grow_refused")
                if self
                    .pending
                    .as_ref()
                    .is_some_and(|(s, _)| s["login"] == login) =>
            {
                let candidate = self.pending.take().unwrap();
                if e["retry"] == true {
                    self.backoff(candidate);
                }
            }
            Some("placed")
                if self
                    .pending
                    .as_ref()
                    .is_some_and(|(s, _)| s["login"] == login) =>
            {
                let revision = e["placementRevision"].as_u64().unwrap_or_default();
                if revision > self.placement_revision {
                    self.placement_revision = revision;
                    self.wall_ready = false;
                }
                let (stream, _) = self.pending.take().unwrap();
                let place = json!({
                    "wall":e["wall"],"position":e["position"],
                    "name":stream["name"],"started_at":stream["started_at"]
                });
                self.owned.insert(login.into(), place);
                self.save();
            }
            Some("timer") if e["id"] == self.serial && self.backing_off => {
                self.backing_off = false;
            }
            Some("timer") if e["id"] == self.serial => {
                let Some((stream, retried)) = self.pending.take() else {
                    return;
                };
                let Some(channel) = stream["login"].as_str() else {
                    return;
                };
                if self.online.get(channel) == Some(&stream)
                    && self.chosen.contains(channel)
                    && !self.slots.iter().any(|s| s["login"] == channel)
                {
                    if retried {
                        log("join_unconfirmed");
                    } else {
                        self.queue.push_front((stream, true));
                    }
                }
            }
            _ => return,
        }
        self.advance();
        self.draw();
    }
}
register!(Join);


