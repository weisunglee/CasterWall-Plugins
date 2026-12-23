mod accrual;
mod client;
mod draw;
mod history;
mod miner;
mod rotation;
mod segments;

mod task;

use accrual::{valid, Selection};
use casterwall_plugin::{
    clock, json, notify, panel, register, set, status, tiles, Catalog, Plugin, Value,
};
use futures::channel::mpsc::{unbounded, UnboundedSender};
use miner::{Board, Control, Miner, Phase, Plan};
use std::rc::Rc;
use task::{watch, Runner, Sender};

const CATALOGS: &[(&str, &str)] = &[("zh-TW", include_str!("../locales/zh-TW.json"))];
const SETTING: &str = "accrual";
const NOTICE: &str = "accrual";
const CREDENTIAL_NOTICE: &str = "credentials";

struct Core {
    runner: Runner,
    board: Rc<Board>,
    controls: UnboundedSender<Control>,
    account: Sender<Option<String>>,
    plan: Sender<Plan>,
}

#[derive(Default)]
pub struct Points {
    catalog: Catalog,
    core: Option<Core>,
    selection: Selection,
    channels: Vec<String>,
    accruing: Vec<String>,
    patrol: bool,
    patrol_selection: Option<Vec<String>>,
    playing: Vec<String>,
    playback: Vec<String>,
    manual: Vec<String>,
    rotation: bool,
    noticed: bool,
    credential_notice: bool,
    stale: bool,
    shown: [String; 3],
}

pub const fn msg(text: &'static str) -> &'static str {
    text
}

fn logins(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|login| valid(login))
        .map(str::to_owned)
        .collect()
}

impl Points {
    fn start(&mut self, locale: &str) {
        self.catalog = Catalog::pick(locale, CATALOGS);
        let board = Rc::new(Board::default());
        let (controls, commands) = unbounded();
        let (account, user) = watch(None);
        let (plan, targets) = watch(Plan::default());
        self.core = Some(Core {
            runner: Runner::new(miner::run(Miner {
                board: board.clone(),
                controls: commands,
                account: user,
                plan: targets,
            })),
            board,
            controls,
            account,
            plan,
        });
    }

    fn active(&self) -> bool {
        self.core
            .as_ref()
            .is_some_and(|core| core.board.view.borrow().phase == Phase::Active)
    }

    fn title(&self, login: &str) -> String {
        self.core
            .as_ref()
            .and_then(|core| {
                core.board
                    .view
                    .borrow()
                    .channels
                    .get(login)
                    .map(|channel| channel.name.clone())
            })
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| login.to_owned())
    }

    fn toggle(&mut self, login: &str) {
        if !self.active()
            || self.rotation
            || self.patrol
            || !self.channels.iter().any(|known| known == login)
        {
            return;
        }
        self.selection.toggle(login);
        let _ = set(SETTING, &json!(self.selection.saved()));
        self.accruing = self.selection.accruing();
        let text = if self.accruing.is_empty() {
            self.catalog
                .tr("No channel is accruing channel points.")
                .to_owned()
        } else {
            let names: Vec<String> = self
                .accruing
                .iter()
                .map(|login| self.title(login))
                .collect();
            self.catalog
                .fmt("Channel points now accrue on {a}.", &[&names.join(", ")])
        };
        self.noticed = notify(&text, Some(NOTICE)).is_ok();
    }

    fn turn(&mut self) {
        let Some(core) = &mut self.core else {
            return;
        };
        let mut accruing = self
            .patrol_selection
            .clone()
            .unwrap_or_else(|| self.selection.accruing());
        let plan = if self.rotation {
            let visible = if self.patrol {
                &self.manual
            } else {
                &self.channels
            };
            let candidates = visible
                .iter()
                .filter(|login| self.playback.contains(login))
                .cloned()
                .collect();
            Plan::Rotation(candidates)
        } else {
            Plan::Fixed {
                visible: self.channels.clone(),
                checks: self.playing.clone(),
                selected: accruing.clone(),
                watching: accruing
                    .iter()
                    .filter(|login| self.playback.contains(login))
                    .cloned()
                    .collect(),
            }
        };
        core.plan.set(plan);
        core.runner.run();
        if self.rotation {
            accruing = core.board.view.borrow().accrual.keys().cloned().collect();
            accruing.sort_unstable();
        }
        let view = core.board.view.borrow();
        let active = view.phase == Phase::Active;
        let unsaved = active && view.message == miner::UNAVAILABLE;
        drop(view);
        if unsaved != self.credential_notice {
            let message = if unsaved {
                self.catalog.tr(miner::UNAVAILABLE)
            } else {
                ""
            };
            if notify(message, Some(CREDENTIAL_NOTICE)).is_ok() {
                self.credential_notice = unsaved;
            }
        }
        if accruing != self.accruing || !active {
            self.accruing = accruing;
            if std::mem::take(&mut self.noticed) {
                let _ = notify("", Some(NOTICE));
            }
        }
        for name in core.board.claimed.take() {
            let _ = notify(
                &self
                    .catalog
                    .fmt("Claimed the channel points reward for {a}", &[&name]),
                None,
            );
        }
        if core.board.dirty.take() || std::mem::take(&mut self.stale) {
            self.draw();
        }
    }

    fn draw(&mut self) {
        let Some(core) = &self.core else {
            return;
        };
        let view = core.board.view.borrow();
        let scene = draw::Scene {
            catalog: &self.catalog,
            view: &view,
            channels: &self.channels,
            accruing: &self.accruing,
            rotation: self.rotation,
            patrol: self.patrol,
            fixed: self.patrol_selection.is_some(),
            offset: clock().offset,
        };
        let (marks, rows, line) = (scene.tiles(), scene.panel(false), scene.line());
        let texts = [marks.to_string(), rows.to_string(), line.to_owned()];
        if texts[0] != self.shown[0] && tiles("coins", &marks).is_ok() {
            self.shown[0].clone_from(&texts[0]);
        }
        if texts[1] != self.shown[1] {
            let sent = match panel(&rows) {
                Err(error)
                    if error == "request"
                        && rows
                            .as_array()
                            .is_some_and(|rows| rows.iter().any(|row| row["type"] == "list")) =>
                {
                    panel(&scene.panel(true))
                }
                result => result,
            };
            if sent.is_ok() {
                self.shown[1].clone_from(&texts[1]);
            }
        }
        if texts[2] != self.shown[2] {
            status(line);
            self.shown[2].clone_from(&texts[2]);
        }
    }
}

impl Plugin for Points {
    fn event(&mut self, event: &Value) {
        if task::deliver(event) {
            self.turn();
            return;
        }
        match event["event"].as_str() {
            Some("start") => self.start(event["locale"].as_str().unwrap_or_default()),
            Some("settings") => {
                self.rotation = event["values"]["mode"] == "rotation";
                if let Some(saved) = event["values"][SETTING].as_str() {
                    self.selection.restore(saved);
                }
            }
            Some("account") => {
                if let Some(core) = &self.core {
                    core.account.set(event["id"].as_str().map(str::to_owned));
                }
            }
            Some("wall") => {
                self.channels = logins(&event["channels"]);
                self.patrol = event["patrol"].as_bool().unwrap_or(false);
                self.manual = logins(&event["manualChannels"]);
                if self.patrol && event["manualChannels"].is_array() {
                    if self.patrol_selection.is_none() {
                        self.selection.display(self.manual.clone());
                        self.patrol_selection = Some(self.selection.accruing());
                    }
                } else {
                    self.patrol_selection = None;
                    self.selection.display(self.channels.clone());
                }
                self.playing = logins(&event["playing"]);
                self.playback = self.playing.clone();
                if self.patrol_selection.is_some() {
                    self.playback.extend(logins(&event["backgroundPlaying"]));
                }
            }
            Some("tile") => self.toggle(event["login"].as_str().unwrap_or_default()),
            Some("action") => {
                let control = match event["id"].as_str() {
                    Some("link") => Control::Link,
                    Some("retry") => Control::Retry,
                    Some("cancel") => Control::Cancel,
                    Some("unlink") => Control::Unlink,
                    Some("clear") => Control::Clear,
                    _ => return,
                };
                if let Some(core) = &self.core {
                    let _ = core.controls.unbounded_send(control);
                }
            }
            _ => return,
        }
        self.stale = true;
        self.turn();
    }
}

register!(Points);


