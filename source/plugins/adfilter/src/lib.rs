use casterwall_plugin::{
    alternate, clock, playlists, register, serve, status, Catalog, Plugin, Value,
};
use std::collections::HashMap;

const PLAYERS: [(&str, &str); 7] = [
    ("embed", "web"),
    ("popout", "web"),
    ("frontpage", "web"),
    ("site", "android"),
    ("thunderdome", "web"),
    ("autoplay", "web"),
    ("picture-by-picture", "web"),
];
const ROTATE_EVERY: u64 = 15_000;
const FORGET_AFTER: u64 = 600_000;
const CHANNELS: usize = 64;
const CATALOGS: [(&str, &str); 1] = [("zh-TW", include_str!("../locales/zh-TW.json"))];

struct Search {
    id: u64,
    playlist: String,
    base: usize,
    step: usize,
}

#[derive(Default)]
struct Channel {
    rotated: Option<u64>,
    switches: u32,
    ad_playlists: u32,
    stripped: usize,
    counted: Option<u64>,
    last_ad: Option<u64>,
    seen: u64,
    search: Option<Search>,
}

#[derive(Default)]
struct AdFilter {
    words: Catalog,
    enabled: Option<bool>,
    channels: HashMap<String, Channel>,
}

fn ad_segment(line: &str) -> bool {
    line.strip_prefix("#EXTINF:")
        .and_then(|rest| rest.split_once(','))
        .is_some_and(|(_, title)| title.starts_with("Amazon") || title.contains('|'))
}

fn has_ads(playlist: &str) -> bool {
    playlist.contains("stitched-ad") || playlist.lines().map(str::trim).any(ad_segment)
}

fn advertising(line: &str) -> bool {
    if line.starts_with("#EXT-X-DATERANGE") {
        ["stitched-ad", "ad-quartile", "twitch-trigger", "Amazon|"]
            .iter()
            .any(|marker| line.contains(marker))
    } else {
        ad_segment(line)
    }
}

fn sequence(playlist: &str) -> u64 {
    playlist
        .lines()
        .find_map(|line| line.trim().strip_prefix("#EXT-X-MEDIA-SEQUENCE:"))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn position(player: &str, platform: &str) -> usize {
    PLAYERS
        .iter()
        .position(|source| *source == (player, platform))
        .unwrap_or(0)
}

impl AdFilter {
    fn report(
        &self,
        channel: &Channel,
        source: usize,
        ads: bool,
        action: &str,
        now: u64,
    ) -> Vec<String> {
        let words = &self.words;
        let last = match channel.last_ad {
            Some(at) => words.fmt("{a}s ago", &[&(now.saturating_sub(at) / 1000)]),
            None => "—".into(),
        };
        vec![
            words.fmt(
                "Ad filter · source {a}/{b}",
                &[&(source + 1), &PLAYERS.len()],
            ),
            words.fmt(
                "Ads {a} · handled {b} · source switches {c} · removed {d}",
                &[
                    &if ads { words.tr("yes") } else { words.tr("no") },
                    &action,
                    &channel.switches,
                    &channel.stripped,
                ],
            ),
            words.fmt(
                "Playlist with ads {a} · last ad {b}",
                &[&channel.ad_playlists, &last],
            ),
        ]
    }

    fn configure(&mut self, enabled: bool) {
        if self.enabled == Some(enabled) {
            return;
        }
        self.enabled = Some(enabled);
        self.channels.clear();
        let _ = playlists(enabled.then_some(PLAYERS[0]));
        status(if enabled {
            self.words.tr("Filtering ads")
        } else {
            self.words.tr("Off")
        });
    }

    fn strip(&mut self, name: &str, id: u64, playlist: &str, source: usize, now: u64) {
        let Some(channel) = self.channels.get_mut(name) else {
            return;
        };
        let mut drop = Vec::new();
        let mut number = sequence(playlist);
        let mut kept = 0;
        for (index, line) in playlist.lines().map(str::trim).enumerate() {
            if advertising(line) {
                drop.push(index);
            }
            if line.starts_with("#EXTINF") {
                if !ad_segment(line) {
                    kept += 1;
                } else if channel.counted.is_none_or(|counted| number > counted) {
                    channel.counted = Some(number);
                    channel.stripped += 1;
                }
                number += 1;
            }
        }
        let action = if kept > 0 { "stripped" } else { "held" };
        let report = self.report(&self.channels[name], source, true, action, now);
        let _ = serve(id, false, &drop, &report);
    }

    fn playlist(&mut self, event: &Value, now: u64) {
        let (Some(id), Some(name), Some(playlist)) = (
            event["id"].as_u64(),
            event["channel"].as_str(),
            event["playlist"].as_str(),
        ) else {
            return;
        };
        if self.channels.len() >= CHANNELS && !self.channels.contains_key(name) {
            self.channels
                .retain(|_, channel| now.saturating_sub(channel.seen) < FORGET_AFTER);
        }
        let source = position(
            event["player"].as_str().unwrap_or_default(),
            event["platform"].as_str().unwrap_or_default(),
        );
        let channel = self.channels.entry(name.to_owned()).or_default();
        channel.seen = now;
        channel.search = None;
        if !has_ads(playlist) {
            let report = self.report(&self.channels[name], source, false, "clean", now);
            let _ = serve(id, false, &[], &report);
            return;
        }
        channel.ad_playlists += 1;
        channel.last_ad = Some(now);
        if channel
            .rotated
            .is_none_or(|at| now.saturating_sub(at) >= ROTATE_EVERY)
        {
            channel.rotated = Some(now);
            let (player, platform) = PLAYERS[(source + 1) % PLAYERS.len()];
            if alternate(id, player, platform).is_ok() {
                channel.search = Some(Search {
                    id,
                    playlist: playlist.to_owned(),
                    base: source,
                    step: 1,
                });
                return;
            }
        }
        self.strip(name, id, playlist, source, now);
    }

    fn alternate(&mut self, event: &Value, now: u64) {
        let Some(id) = event["id"].as_u64() else {
            return;
        };
        let Some((name, channel)) = self.channels.iter_mut().find(|(_, channel)| {
            channel
                .search
                .as_ref()
                .is_some_and(|search| search.id == id)
        }) else {
            return;
        };
        let name = name.clone();
        let Some(mut search) = channel.search.take() else {
            return;
        };
        if event["playlist"]
            .as_str()
            .is_some_and(|other| !has_ads(other))
        {
            channel.switches += 1;
            channel.rotated = None;
            let source = (search.base + search.step) % PLAYERS.len();
            let report = self.report(&self.channels[&name], source, true, "switched", now);
            let _ = serve(id, true, &[], &report);
            return;
        }
        search.step += 1;
        if search.step < PLAYERS.len() {
            let (player, platform) = PLAYERS[(search.base + search.step) % PLAYERS.len()];
            match alternate(id, player, platform) {
                Ok(()) => {
                    channel.search = Some(search);
                    return;
                }
                Err(error) if error == "request" => return,
                Err(_) => {}
            }
        }
        self.strip(&name, id, &search.playlist, search.base, now);
    }
}

impl Plugin for AdFilter {
    fn event(&mut self, event: &Value) {
        match event["event"].as_str() {
            Some("start") => {
                self.words = Catalog::pick(event["locale"].as_str().unwrap_or_default(), &CATALOGS);
            }
            Some("settings") => {
                self.configure(event["values"]["enabled"].as_bool().unwrap_or(true));
            }
            Some("playlist") => self.playlist(event, clock().elapsed),
            Some("alternate") => self.alternate(event, clock().elapsed),
            _ => {}
        }
    }
}

register!(AdFilter);


