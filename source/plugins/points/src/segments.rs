use crate::{
    client::{Client, Fault, Link, Master, Result, TV_AGENT},
    task::{fetch, now, Reply},
};
use casterwall_plugin::{clock, Request};
use std::collections::{BTreeSet, VecDeque};

const HEAD_LIMIT: usize = 16;
const MAX_AGE: u64 = 720_000;
const MARGIN: u64 = 90_000;
const BACKOFF: u64 = 30_000;
const HISTORY: usize = 512;
const HISTORY_BYTES: usize = 512 * 1024;

struct Source {
    url: String,
    refresh: u64,
    expires: Option<u64>,
    replacement: bool,
}

impl Source {
    fn resolve(master: Master, replacement: bool) -> Result<Self> {
        let url = entries(&master.playlist, "#EXT-X-STREAM-INF:")?
            .min_by_key(|(attributes, _)| bandwidth(attributes))
            .map(|(_, url)| url.to_owned())
            .ok_or(Fault::Invalid)?;
        Ok(Self {
            url,
            refresh: now().saturating_add(MAX_AGE),
            expires: master.expires,
            replacement,
        })
    }

    fn set_deadline(&mut self, date: Option<&str>) {
        let Some(expires) = self.expires.take() else {
            return;
        };
        let server = date
            .and_then(|text| httpdate::parse_http_date(text).ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_secs().saturating_mul(1000));
        let remaining = expires
            .saturating_mul(1000)
            .saturating_sub(server.unwrap_or_else(|| clock().unix))
            .saturating_sub(MARGIN);
        let lifetime = if self.replacement && remaining == 0 {
            if server.is_some() {
                BACKOFF
            } else {
                MAX_AGE
            }
        } else {
            remaining
        };
        self.refresh = self.refresh.min(now().saturating_add(lifetime));
    }
}

fn bandwidth(attributes: &str) -> u128 {
    let mut quoted = false;
    attributes
        .split(|ch| {
            if ch == '"' {
                quoted = !quoted;
            }
            ch == ',' && !quoted
        })
        .find_map(|field| field.trim().strip_prefix("BANDWIDTH=")?.parse::<u64>().ok())
        .map(u128::from)
        .unwrap_or(u128::MAX)
}

fn entries<'a>(
    body: &'a str,
    tag: &'static str,
) -> Result<impl Iterator<Item = (&'a str, &'a str)>> {
    let mut lines = body
        .trim_start_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err(Fault::Invalid);
    }
    let mut pending = None;
    Ok(lines.filter_map(move |line| {
        if let Some(value) = line.strip_prefix(tag) {
            pending = Some(value);
        }
        if line.starts_with('#') {
            return None;
        }
        let value = pending.take()?;
        let authority = line
            .strip_prefix("https://")?
            .split(['/', '?', '#'])
            .next()?;
        if authority.is_empty()
            || authority.contains('@')
            || line.contains('\\')
            || line.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return None;
        }
        Some((value, line))
    }))
}

async fn request(method: &str, url: &str) -> Result<Reply> {
    let reply = fetch(&Request {
        method,
        url,
        headers: &[("User-Agent", TV_AGENT)],
        body: None,
    })
    .await
    .ok_or(Fault::Network)?;
    match reply.status {
        200..=299 => Ok(reply),
        429 => Err(Fault::Limited),
        400..=499 => Err(Fault::Offline),
        _ => Err(Fault::Network),
    }
}

#[derive(Default)]
pub struct Feed {
    source: Option<Source>,
    retry: u64,
    expired_once: bool,
    seen: BTreeSet<String>,
    started: bool,
}

impl Feed {
    async fn prepare(&mut self, client: &Client, link: Option<&Link>, login: &str) -> Result<()> {
        let time = now();
        if time < self.retry {
            return self.source.as_ref().map(|_| ()).ok_or(Fault::Network);
        }
        if self
            .source
            .as_ref()
            .is_some_and(|source| time < source.refresh)
        {
            return Ok(());
        }
        match client
            .master(link, login)
            .await
            .and_then(|master| Source::resolve(master, self.source.is_some()))
        {
            Ok(source) => {
                self.retry = 0;
                self.source = Some(source);
                Ok(())
            }
            Err(fault) => {
                self.retry = now().saturating_add(BACKOFF);
                if fault == Fault::Offline {
                    self.source = None;
                }
                if self.source.is_some() && matches!(fault, Fault::Network | Fault::Timeout) {
                    Ok(())
                } else {
                    Err(fault)
                }
            }
        }
    }

    fn batch<'a>(&mut self, body: &'a str) -> Result<VecDeque<&'a str>> {
        let mut listed = BTreeSet::new();
        let mut batch = VecDeque::new();
        for (_, url) in entries(body, "#EXTINF:")? {
            if listed.insert(url) && !self.seen.contains(url) {
                if self.started && batch.len() == HEAD_LIMIT {
                    continue;
                }
                batch.push_back(url);
                if batch.len() > HEAD_LIMIT {
                    if let Some(skipped) = batch.pop_front() {
                        self.seen.insert(skipped.to_owned());
                    }
                }
            }
        }
        if listed.is_empty() {
            return Err(Fault::Invalid);
        }
        if self.seen.len() > HISTORY
            || self.seen.iter().map(String::len).sum::<usize>() > HISTORY_BYTES
        {
            self.seen.retain(|url| listed.contains(url.as_str()));
        }
        self.started = true;
        Ok(batch)
    }

    async fn visit(&mut self) -> Result<usize> {
        let source = self.source.as_mut().ok_or(Fault::Network)?;
        let playlist = request("GET", &source.url).await?;
        source.set_deadline(playlist.date.as_deref());
        let batch = self.batch(&playlist.body)?;
        let count = batch.len();
        for url in batch {
            request("HEAD", url).await?;
            self.seen.insert(url.to_owned());
            self.expired_once = false;
        }
        Ok(count)
    }
}

pub async fn pull(
    client: &Client,
    link: Option<&Link>,
    login: &str,
    feed: &mut Feed,
) -> Result<usize> {
    feed.prepare(client, link, login).await?;
    let result = feed.visit().await;
    if result == Err(Fault::Offline) {
        feed.source = None;
        feed.retry = if feed.expired_once {
            now().saturating_add(BACKOFF)
        } else {
            0
        };
        feed.expired_once = true;
    }
    result
}


