use crate::segments::{self, Feed};
use crate::task::{fetch, now, Reply};
use base64::{engine::general_purpose::STANDARD, Engine};
use casterwall_plugin::{json, random, Request, Value};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub const CLIENT: &str = "ue6666qo983tsx6so1t0vnawi233wa";
pub(crate) const TV_AGENT: &str = "Mozilla/5.0 (Linux; Android 7.1; Smart Box C1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/108.0.0.0 Safari/537.36";
const WEB_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:85.0) Gecko/20100101 Firefox/85.0";
pub const FALLBACK_VERSION: &str = "ef928475-9403-42f2-8a34-55784bd08e16";
const SCOPES: &str =
    "channel_read chat:read user_blocks_edit user_blocks_read user_follows_edit user_read";
pub const ACTIVATE: &str = "https://www.twitch.tv/activate";
const GQL: &str = "https://gql.twitch.tv/gql";
const USHER: &str = "https://usher.ttvnw.net/api/channel/hls";
const OAUTH: &str = "https://id.twitch.tv/oauth2";
const WEB: &str = "https://www.twitch.tv";
const FORM: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");

type Operation = (&'static str, &'static str);
const PLAYBACK_TOKEN: Operation = (
    "PlaybackAccessToken",
    "ed230aa1e33e07eebb8928504583da78a5173989fadfb1ac94be06a04f3cdbe9",
);
const STREAM_INFO: Operation = (
    "VideoPlayerStreamInfoOverlayChannel",
    "198492e0857f6aedead9665c81c5a06d67b25b58034649687124083ff288597d",
);
const POINTS_CONTEXT: Operation = (
    "ChannelPointsContext",
    "7fe050e3761eb2cf258d70ee1a21cbd76fa8cf3d7e7b12fc437e7029d446b5e3",
);
const CLAIM_POINTS: Operation = (
    "ClaimCommunityPoints",
    "46aaeebe02c99afdf4fc97c7c0cba964124bf6b0af229395f1f6d1feed05b3d0",
);

const LIVE_RECHECK: u64 = 120_000;
const OFFLINE_RECHECK: u64 = 60_000;
const REPORT_EVERY: u64 = 20_000;
const REDIRECTS: usize = 3;

#[derive(Debug, PartialEq)]
pub enum Fault {
    Unauthorized,
    Network,
    Invalid,
    Outdated,
    Offline,
    Timeout,
    Limited,
    Denied,
}

pub type Result<T> = std::result::Result<T, Fault>;

#[derive(Clone, Deserialize, Serialize)]
pub struct Link {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_validation: bool,
    pub user_id: String,
    pub login: String,
    device_id: String,
}

impl Link {
    pub fn can_refresh(&self) -> bool {
        !self.refresh_token.is_empty()
    }
}

#[derive(Deserialize)]
pub struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
}

#[derive(Deserialize)]
struct Identity {
    client_id: String,
    login: String,
    user_id: String,
}

#[derive(Deserialize)]
pub struct Device {
    device_code: String,
    pub user_code: String,
    verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

impl Device {
    pub fn page(&self) -> &str {
        if self.verification_uri.starts_with(ACTIVATE) {
            &self.verification_uri
        } else {
            ACTIVATE
        }
    }
}

pub enum Poll {
    Pending,
    SlowDown,
    Done(Tokens),
}

#[derive(Debug, PartialEq)]
pub struct Context {
    pub channel_id: String,
    pub name: String,
    pub amount: Option<u64>,
    pub balance: Option<u64>,
    pub claim: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Live {
    channel_id: String,
    broadcast_id: String,
    game: Option<(String, String)>,
}

pub(crate) struct Master {
    pub playlist: String,
    pub expires: Option<u64>,
}

fn expiry(token: &str) -> Option<u64> {
    serde_json::from_str::<Value>(token).ok()?["expires"].as_u64()
}

#[derive(Default)]
pub struct Watching {
    live: Option<Live>,
    checked: Option<u64>,
    feed: Feed,
    reported: Option<u64>,
    spade: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Progress {
    pub live: bool,
    pub segments: usize,
    pub reported: bool,
}

pub fn due(last: Option<u64>, now: u64, every: u64) -> bool {
    last.is_none_or(|at| now.saturating_sub(at) >= every)
}

pub fn hex(bytes: usize) -> String {
    random(bytes).unwrap_or_else(|_| "0".repeat(bytes * 2))
}

fn remote(url: &str) -> bool {
    url.starts_with("https://")
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn success(status: u16) -> bool {
    (200..300).contains(&status)
}

fn decode<T: DeserializeOwned>(reply: Reply) -> Result<T> {
    match reply.status {
        429 => Err(Fault::Limited),
        403 => Err(Fault::Denied),
        401 => Err(Fault::Unauthorized),
        status if success(status) => serde_json::from_str(&reply.body).map_err(|_| Fault::Invalid),
        _ => Err(Fault::Network),
    }
}

async fn send(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Result<Reply> {
    fetch(&Request {
        method,
        url,
        headers,
        body,
    })
    .await
    .ok_or(Fault::Network)
}

fn target(from: &str, location: &str) -> Option<String> {
    if remote(location) {
        return Some(location.to_owned());
    }
    let origin = from.get(..from[8..].find('/').map_or(from.len(), |at| at + 8))?;
    location
        .starts_with('/')
        .then(|| format!("{origin}{location}"))
}

async fn text(url: &str, agent: &str) -> Result<String> {
    let mut url = url.to_owned();
    for _ in 0..=REDIRECTS {
        let reply = send("GET", &url, &[("User-Agent", agent)], None).await?;
        if success(reply.status) {
            return Ok(reply.body);
        }
        let moved = matches!(reply.status, 301 | 302 | 303 | 307 | 308);
        match reply.location.filter(|_| moved) {
            Some(location) => url = target(&url, &location).ok_or(Fault::Network)?,
            None => break,
        }
    }
    Err(Fault::Network)
}

fn settings_url(page: &str) -> Option<&str> {
    let mut from = 0;
    while let Some(found) = page[from..].find("https://") {
        let start = from + found;
        let rest = &page[start..];
        let prefix = [
            "https://static.twitchcdn.net/config/settings",
            "https://assets.twitch.tv/config/settings",
        ]
        .into_iter()
        .find(|prefix| rest.starts_with(prefix));
        if let Some(prefix) = prefix {
            let tail = &rest[prefix.len()..];
            let run = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
                .unwrap_or(tail.len());
            if let Some(end) = tail[..run].find(".js") {
                return Some(&rest[..prefix.len() + end + 3]);
            }
        }
        from = start + 8;
    }
    None
}

fn spade_url(settings: &str) -> Option<String> {
    let rest = settings.split_once(r#""spade_url":""#)?.1;
    let url = rest.split_once('"')?.0.replace("\\/", "/");
    (!url.is_empty() && remote(&url)).then_some(url)
}

fn build_id(page: &str) -> Option<&str> {
    let mut rest = page;
    while let Some((_, after)) = rest.split_once("window.__twilightBuildID") {
        rest = after;
        let Some(value) = after
            .trim_start()
            .strip_prefix('=')
            .and_then(|value| value.trim_start().strip_prefix('"'))
        else {
            continue;
        };
        let Some(id) = value.get(..36).filter(|_| value[36..].starts_with('"')) else {
            continue;
        };
        let shaped = id.bytes().enumerate().all(|(at, byte)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
        if shaped {
            return Some(id);
        }
    }
    None
}

#[derive(Clone)]
pub struct Client {
    session: String,
    version: String,
    device: String,
}

impl Default for Client {
    fn default() -> Self {
        Self {
            session: hex(16),
            version: FALLBACK_VERSION.into(),
            device: hex(16),
        }
    }
}

fn display_name(channel: &Value) -> String {
    channel["displayName"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect()
}

impl Client {
    pub async fn refresh_version(&mut self) {
        if let Ok(page) = text(WEB, WEB_AGENT).await {
            if let Some(version) = build_id(&page) {
                self.version = version.to_owned();
            }
        }
    }

    async fn operation(
        &self,
        link: Option<&Link>,
        (name, hash): Operation,
        variables: Value,
    ) -> Result<Value> {
        let request = json!({
            "operationName": name,
            "variables": variables,
            "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}},
        });
        self.query(link, name, request).await
    }

    async fn query(&self, link: Option<&Link>, name: &str, request: Value) -> Result<Value> {
        let authorization = link.map(|link| format!("OAuth {}", link.access_token));
        let mut headers = vec![
            ("User-Agent", TV_AGENT),
            ("Content-Type", "application/json"),
            ("Client-Id", CLIENT),
            ("Client-Session-Id", self.session.as_str()),
            ("Client-Version", self.version.as_str()),
            (
                "X-Device-Id",
                link.map_or(self.device.as_str(), |link| link.device_id.as_str()),
            ),
        ];
        if let Some(authorization) = &authorization {
            headers.push(("Authorization", authorization));
        }
        let request = request.to_string();
        let mut body: Value = decode(send("POST", GQL, &headers, Some(&request)).await?)?;
        if let Some(errors) = body.get("errors").filter(|errors| !errors.is_null()) {
            let errors = errors.as_array().ok_or(Fault::Invalid)?;
            let code = |value: &str| {
                errors
                    .iter()
                    .any(|error| error["extensions"]["code"] == value)
            };
            if code("PERSISTED_QUERY_NOT_FOUND") {
                return Err(Fault::Outdated);
            }
            if code("RATE_LIMITED") {
                return Err(Fault::Limited);
            }
            if code("FORBIDDEN") {
                return Err(Fault::Denied);
            }
            let has = |needle: &str| {
                errors.iter().any(|error| {
                    error["message"].as_str().is_some_and(|message| {
                        message
                            .to_ascii_lowercase()
                            .contains(&needle.to_ascii_lowercase())
                    })
                })
            };
            if has("PersistedQueryNotFound") {
                return Err(Fault::Outdated);
            }
            if has("failed integrity check") {
                return Err(Fault::Denied);
            }
            if has("unauthorized") || code("UNAUTHENTICATED") || code("UNAUTHORIZED") {
                return Err(Fault::Unauthorized);
            }
            if body["data"].is_null() || (!errors.is_empty() && name != PLAYBACK_TOKEN.0) {
                return Err(Fault::Invalid);
            }
        }
        Ok(body["data"].take())
    }

    pub(crate) async fn master(&self, link: Option<&Link>, login: &str) -> Result<Master> {
        let data = self
            .operation(
                link,
                PLAYBACK_TOKEN,
                json!({
                    "login": login,
                    "isLive": true,
                    "isVod": false,
                    "vodID": "",
                    "playerType": "site",
                    "platform": "web",
                }),
            )
            .await?;
        let token = &data["streamPlaybackAccessToken"];
        let signature = token["signature"].as_str().ok_or(Fault::Invalid)?;
        let value = token["value"].as_str().ok_or(Fault::Invalid)?;
        let url = format!(
            "{USHER}/{login}.m3u8?{}",
            form(&[
                ("sig", signature),
                ("token", value),
                ("allow_source", "true"),
                ("fast_bread", "true"),
            ])
        );
        let master = send("GET", &url, &[("User-Agent", TV_AGENT)], None).await?;
        match master.status {
            status if success(status) => Ok(Master {
                playlist: master.body,
                expires: expiry(value),
            }),
            404 => Err(Fault::Offline),
            _ => Err(Fault::Network),
        }
    }

    pub async fn device(&self) -> Result<Device> {
        decode(
            send(
                "POST",
                &format!("{OAUTH}/device"),
                &[("User-Agent", TV_AGENT), FORM],
                Some(&form(&[("client_id", CLIENT), ("scopes", SCOPES)])),
            )
            .await?,
        )
    }

    pub async fn poll(&self, device: &Device) -> Result<Poll> {
        let reply = send(
            "POST",
            &format!("{OAUTH}/token"),
            &[("User-Agent", TV_AGENT), FORM],
            Some(&form(&[
                ("client_id", CLIENT),
                ("scopes", SCOPES),
                ("device_code", &device.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])),
        )
        .await?;
        if reply.status != 400 {
            return decode(reply).map(Poll::Done);
        }
        let body: Value = serde_json::from_str(&reply.body).map_err(|_| Fault::Invalid)?;
        match body["message"].as_str() {
            Some("authorization_pending") => Ok(Poll::Pending),
            Some("slow_down") => Ok(Poll::SlowDown),
            _ => Err(Fault::Unauthorized),
        }
    }

    async fn identity(&self, token: &str) -> Result<Identity> {
        let identity: Identity = decode(
            send(
                "GET",
                &format!("{OAUTH}/validate"),
                &[("Authorization", &format!("OAuth {token}"))],
                None,
            )
            .await?,
        )?;
        if identity.client_id != CLIENT || identity.user_id.is_empty() {
            return Err(Fault::Unauthorized);
        }
        Ok(identity)
    }

    pub async fn bind(&self, tokens: Tokens, user: &str) -> Result<Option<Link>> {
        let identity = self.identity(&tokens.access_token).await?;
        Ok((identity.user_id == user).then(|| Link {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            needs_validation: false,
            user_id: identity.user_id,
            login: identity.login,
            device_id: hex(16),
        }))
    }

    pub async fn validate(&self, link: &Link) -> Result<()> {
        if self.identity(&link.access_token).await?.user_id == link.user_id {
            Ok(())
        } else {
            Err(Fault::Unauthorized)
        }
    }

    pub async fn refresh(&self, link: &mut Link) -> Result<()> {
        if link.refresh_token.is_empty() {
            return Err(Fault::Unauthorized);
        }
        let reply = send(
            "POST",
            &format!("{OAUTH}/token"),
            &[("User-Agent", TV_AGENT), FORM],
            Some(&form(&[
                ("grant_type", "refresh_token"),
                ("client_id", CLIENT),
                ("refresh_token", &link.refresh_token),
            ])),
        )
        .await?;
        if matches!(reply.status, 400 | 401) {
            let body: Value = serde_json::from_str(&reply.body).map_err(|_| Fault::Invalid)?;
            if body["error"] == "invalid_grant"
                || body["message"].as_str().is_some_and(|message| {
                    message.eq_ignore_ascii_case("invalid refresh token")
                        || message.eq_ignore_ascii_case("invalid_grant")
                })
            {
                return Err(Fault::Unauthorized);
            }
            return Err(Fault::Invalid);
        }
        let tokens: Tokens = decode(reply)?;
        if tokens.access_token.is_empty() {
            return Err(Fault::Invalid);
        }
        link.access_token = tokens.access_token;
        if !tokens.refresh_token.is_empty() {
            link.refresh_token = tokens.refresh_token;
        }
        link.needs_validation = true;
        Ok(())
    }

    pub async fn context(&self, link: &Link, login: &str) -> Result<Option<Context>> {
        let data = self
            .operation(Some(link), POINTS_CONTEXT, json!({"channelLogin": login}))
            .await?;
        let channel = &data["community"]["channel"];
        if channel.is_null() {
            return Ok(None);
        }
        let points = &channel["self"]["communityPoints"];
        let available = points.get("availableClaim").ok_or(Fault::Invalid)?;
        let claim = if available.is_null() {
            None
        } else {
            Some(
                available["id"]
                    .as_str()
                    .filter(|id| !id.trim().is_empty())
                    .ok_or(Fault::Invalid)?
                    .to_owned(),
            )
        };
        let id = channel["id"]
            .as_str()
            .filter(|id| !id.trim().is_empty() && id.len() <= 64)
            .ok_or(Fault::Invalid)?;
        Ok(Some(Context {
            channel_id: id.into(),
            name: display_name(channel),
            balance: points["balance"].as_u64(),
            amount: available["points"].as_u64(),
            claim,
        }))
    }

    pub async fn channel_name(&self, link: &Link, id: &str) -> Result<String> {
        let operation = "ChannelDisplayName";
        let request = json!({
            "operationName": operation,
            "variables": {"id": id},
            "query": "query ChannelDisplayName($id: ID!) { user(id: $id) { id displayName } }",
        });
        let data = self.query(Some(link), operation, request).await?;
        if data["user"]["id"] != id {
            return Err(Fault::Invalid);
        }
        Ok(display_name(&data["user"]))
    }

    pub async fn claim(
        &self,
        link: &Link,
        channel_id: &str,
        claim_id: &str,
    ) -> Result<Option<u64>> {
        let data = self
            .operation(
                Some(link),
                CLAIM_POINTS,
                json!({"input": {"channelID": channel_id, "claimID": claim_id}}),
            )
            .await?;
        let outcome = &data["claimCommunityPoints"];
        if outcome["claim"]["id"].as_str() != Some(claim_id) || !outcome["error"].is_null() {
            return Err(Fault::Invalid);
        }
        Ok(outcome["claim"]["points"].as_u64())
    }

    async fn stream(&self, link: Option<&Link>, login: &str) -> Result<Option<Live>> {
        let data = self
            .operation(link, STREAM_INFO, json!({"channel": login}))
            .await?;
        let user = &data["user"];
        let (Some(channel_id), Some(broadcast_id)) =
            (user["id"].as_str(), user["stream"]["id"].as_str())
        else {
            return Ok(None);
        };
        let game = &user["broadcastSettings"]["game"];
        Ok(Some(Live {
            channel_id: channel_id.into(),
            broadcast_id: broadcast_id.into(),
            game: game["id"]
                .as_str()
                .zip(game["name"].as_str())
                .map(|(id, name)| (id.into(), name.into())),
        }))
    }

    async fn spade(&self, login: &str) -> Result<String> {
        let page = text(&format!("{WEB}/{login}"), WEB_AGENT).await?;
        let settings = text(settings_url(&page).ok_or(Fault::Invalid)?, WEB_AGENT).await?;
        spade_url(&settings).ok_or(Fault::Invalid)
    }

    async fn report(&self, link: &Link, login: &str, live: &Live, spade: &str) -> Result<()> {
        let mut event = json!([{
            "event": "minute-watched",
            "properties": {
                "channel_id": live.channel_id,
                "broadcast_id": live.broadcast_id,
                "player": "site",
                "user_id": link.user_id,
                "live": true,
                "channel": login,
            },
        }]);
        if let Some((id, name)) = &live.game {
            event[0]["properties"]["game"] = json!(name);
            event[0]["properties"]["game_id"] = json!(id);
        }
        let sent = send(
            "POST",
            spade,
            &[("User-Agent", TV_AGENT), FORM],
            Some(&form(&[("data", &STANDARD.encode(event.to_string()))])),
        )
        .await?;
        if sent.status == 204 {
            Ok(())
        } else {
            Err(Fault::Network)
        }
    }

    pub async fn accrue(&self, link: &Link, login: &str, state: &mut Watching) -> Result<Progress> {
        let now = now();
        let every = if state.live.is_some() {
            LIVE_RECHECK
        } else {
            OFFLINE_RECHECK
        };
        if due(state.checked, now, every) {
            let live = self.stream(Some(link), login).await?;
            let broadcast =
                |live: &Option<Live>| live.as_ref().map(|live| live.broadcast_id.clone());
            if broadcast(&live) != broadcast(&state.live) {
                state.feed = Feed::default();
            }
            state.live = live;
            state.checked = Some(now);
        }
        let Some(live) = state.live.clone() else {
            return Ok(Progress::default());
        };
        let segments = match segments::pull(self, Some(link), login, &mut state.feed).await {
            Ok(segments) => segments,
            Err(fault) => {
                if fault == Fault::Offline {
                    state.checked = None;
                }
                return Err(fault);
            }
        };
        let mut reported = false;
        if due(state.reported, now, REPORT_EVERY) {
            state.reported = Some(now);
            let spade = match &state.spade {
                Some(url) => url.clone(),
                None => self.spade(login).await?,
            };
            match self.report(link, login, &live, &spade).await {
                Ok(()) => {
                    state.spade = Some(spade);
                    reported = true;
                }
                Err(fault) => {
                    state.spade = None;
                    return Err(fault);
                }
            }
        }
        Ok(Progress {
            live: true,
            segments,
            reported,
        })
    }
}


