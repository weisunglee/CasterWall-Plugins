use crate::{
    accrual::ACCRUE_LIMIT,
    client::{due, Client, Context, Fault, Link, Poll, Progress, Watching},
    history::{self, Entry, Ledger, Summary},
    msg,
    rotation::Rotation,
    task::{now, sleep, timeout, until, watch, Receiver},
};
use casterwall_plugin::{clock, forget, keep, log, open, secret, RestartHold};
use futures::{
    channel::mpsc::UnboundedReceiver, future::LocalBoxFuture, select_biased,
    stream::FuturesUnordered, FutureExt, StreamExt,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    pin::pin,
    rc::Rc,
};

const PARALLEL: usize = 2;
const ROUND: u64 = 2_000;
const IDLE: u64 = 30_000;
const RECHECK: u64 = 60_000;
const ACCRUE_EVERY: u64 = 6_000;
const TIMEOUT: u64 = 12_000;
const READ_RETRIES: [u64; 2] = [60_000, 300_000];
const WRITE_RETRIES: [u64; 2] = [2_000, 8_000];
const HEARTBEAT: u64 = 15_000;
pub const UNAVAILABLE: &str = "Could not access system credentials. Unlock the keychain or close other CasterWall windows and try again.";

pub enum Control {
    Link,
    Retry,
    Cancel,
    Unlink,
    Clear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Off,
    Unlinked,
    Credentials,
    Linking,
    Code,
    Active,
}

#[derive(Clone, Default)]
pub struct Tally {
    pub balance: Option<u64>,
    pub credited: bool,
    pub claimed: u32,
    pub name: String,
    pub id: String,
    pub status: &'static str,
}

#[derive(Default)]
struct Track {
    tally: Tally,
    checked: Option<u64>,
    pending: Option<String>,
}

#[derive(Clone, Default)]
pub struct Earning {
    pub segments: u64,
    pub reports: u32,
    pub status: &'static str,
}

#[derive(Default)]
pub struct View {
    pub phase: Phase,
    pub message: &'static str,
    pub code: String,
    pub history: Vec<Entry>,
    pub summaries: HashMap<String, Summary>,
    pub storage_error: bool,
    pub channels: HashMap<String, Tally>,
    pub accrual: HashMap<String, Earning>,
}

#[derive(Default)]
pub struct Board {
    pub view: RefCell<View>,
    pub claimed: RefCell<Vec<String>>,
    pub dirty: Cell<bool>,
}

enum Step {
    Account,
    Failed(&'static str),
}

enum End {
    Account,
    Unlinked,
    Expired,
}

pub struct Miner {
    pub board: Rc<Board>,
    pub controls: UnboundedReceiver<Control>,
    pub account: Receiver<Option<String>>,
    pub plan: Receiver<Plan>,
}

#[derive(Clone, PartialEq)]
pub enum Plan {
    Fixed {
        visible: Vec<String>,
        checks: Vec<String>,
        selected: Vec<String>,
        watching: Vec<String>,
    },
    Rotation(Vec<String>),
}

impl Default for Plan {
    fn default() -> Self {
        Self::Fixed {
            visible: vec![],
            checks: vec![],
            selected: vec![],
            watching: vec![],
        }
    }
}

pub fn today() -> i64 {
    let clock = clock();
    (clock.unix as i64 / 1000 + i64::from(clock.offset) * 60).div_euclid(86_400)
}

fn stamp() -> i64 {
    clock().unix as i64
}

pub async fn run(mut miner: Miner) {
    let mut gql = Client::default();
    let mut notice = "";
    'account: loop {
        let user = miner.signed_in().await;
        let mut read_retries = READ_RETRIES.into_iter();
        let mut read_failed = false;
        let mut link = loop {
            match secret() {
                Ok(Some(saved)) => {
                    log("vault_read_ok");
                    break match serde_json::from_str::<Link>(&saved) {
                        Ok(link) if link.user_id == user => Some(link),
                        Ok(_) => {
                            forget_link("link_forgotten_account_mismatch");
                            None
                        }
                        Err(_) => {
                            forget_link("link_forgotten_malformed");
                            None
                        }
                    };
                }
                Ok(None) => {
                    log("vault_read_absent");
                    break None;
                }
                Err(_) => {
                    if !read_failed {
                        read_failed = true;
                        log("vault_read_unavailable");
                        miner.show(Phase::Credentials, UNAVAILABLE, "");
                    }
                    let delay = read_retries.next();
                    let retry = async {
                        match delay {
                            Some(delay) => sleep(delay).await,
                            None => std::future::pending().await,
                        }
                    };
                    select_biased! {
                        _ = miner.account.changed().fuse() => {
                            notice = "";
                            continue 'account;
                        },
                        _ = wait_for_retry(&mut miner.controls).fuse() => {
                            read_retries = READ_RETRIES.into_iter();
                        },
                        _ = retry.fuse() => {},
                    }
                }
            }
        };
        if miner.account.get().as_deref() != Some(user.as_str()) {
            notice = "";
            continue;
        }
        loop {
            let current = match link.take() {
                Some(link) => link,
                None => {
                    if let Step::Account = miner.wait_link(&user, notice).await {
                        break;
                    }
                    match miner.link(&gql, &user).await {
                        Ok(link) => link,
                        Err(Step::Account) => break,
                        Err(Step::Failed(message)) => {
                            notice = message;
                            continue;
                        }
                    }
                }
            };
            match miner.mine(&mut gql, current).await {
                End::Account => break,
                End::Unlinked => {
                    notice = if forget_link("link_forgotten_unlinked") {
                        msg("Channel points unlinked.")
                    } else {
                        UNAVAILABLE
                    };
                }
                End::Expired => {
                    forget_link("link_forgotten_expired");
                    notice = msg("Channel points authorization has expired. Link again.");
                }
            }
        }
        notice = "";
    }
}

fn forget_link(code: &str) -> bool {
    if forget().is_ok() {
        log(code);
        true
    } else {
        log("link_forget_failed");
        false
    }
}

async fn wait_for_retry(controls: &mut UnboundedReceiver<Control>) {
    while !matches!(controls.select_next_some().await, Control::Retry) {}
}

fn store(link: &Link) -> Result<(), String> {
    keep(&serde_json::to_string(link).map_err(|error| error.to_string())?)
}

impl Miner {
    fn show(&self, phase: Phase, message: &'static str, code: &str) {
        self.publish(View {
            phase,
            message,
            code: code.to_owned(),
            ..Default::default()
        });
    }

    fn publish(&self, view: View) {
        *self.board.view.borrow_mut() = view;
        self.board.dirty.set(true);
    }

    async fn signed_in(&mut self) -> String {
        loop {
            if let Some(user) = self.account.get() {
                return user;
            }
            self.show(Phase::Off, "", "");
            select_biased! {
                _ = self.account.changed().fuse() => {}
                _ = self.controls.select_next_some() => {}
            }
        }
    }

    async fn wait_link(&mut self, user: &str, notice: &'static str) -> Step {
        let mut ledger = Ledger::open(user, today());
        let mut publish = true;
        loop {
            if ledger.roll(today()) || publish {
                ledger.save();
                self.publish(View {
                    phase: Phase::Unlinked,
                    message: notice,
                    history: ledger.history().into_iter().flatten().cloned().collect(),
                    summaries: ledger.channels().cloned().unwrap_or_default(),
                    storage_error: ledger.error,
                    ..Default::default()
                });
                publish = false;
            }
            select_biased! {
                _ = self.account.changed().fuse() => return Step::Account,
                control = self.controls.select_next_some() => match control {
                    Control::Link => return Step::Failed(""),
                    Control::Clear => {
                        ledger.clear();
                        publish = true;
                    }
                    _ => {}
                },
                _ = sleep(IDLE).fuse() => {}
            }
        }
    }

    async fn link(&mut self, gql: &Client, user: &str) -> Result<Link, Step> {
        self.show(
            Phase::Linking,
            msg("Requesting a link code from Twitch…"),
            "",
        );
        let device = gql.device().await.map_err(|_| {
            log("device_failed");
            Step::Failed(msg("Could not get a Twitch link code. Try again later."))
        })?;
        let opened = open(device.page()).is_ok();
        self.show(
            Phase::Code,
            if opened {
                msg("Confirm the code and authorize in the browser.")
            } else {
                msg("Open the activation page manually and enter the code.")
            },
            &device.user_code,
        );
        let deadline = now() + device.expires_in.saturating_mul(1000);
        let mut interval = device.interval.clamp(1, 30) * 1000;
        let tokens = loop {
            select_biased! {
                _ = self.account.changed().fuse() => return Err(Step::Account),
                control = self.controls.select_next_some() => match control {
                    Control::Cancel => return Err(Step::Failed(msg("Linking channel points canceled."))),
                    _ => continue,
                },
                _ = sleep(interval).fuse() => {}
            }
            if now() >= deadline {
                return Err(Step::Failed(msg("The link code expired. Link again.")));
            }
            match gql.poll(&device).await {
                Ok(Poll::Done(tokens)) => break tokens,
                Ok(Poll::SlowDown) => interval += 5_000,
                Ok(Poll::Pending) | Err(Fault::Network) => {}
                Err(_) => {
                    return Err(Step::Failed(msg(
                        "Twitch rejected the link request. Link again.",
                    )))
                }
            }
        };
        self.show(Phase::Linking, msg("Confirming the Twitch account…"), "");
        let link = match gql.bind(tokens, user).await {
            Ok(Some(link)) => link,
            Ok(None) => return Err(Step::Failed(msg(
                "Link channel points with the Twitch account currently signed in to CasterWall.",
            ))),
            Err(_) => {
                return Err(Step::Failed(msg(
                    "Could not confirm the Twitch account. Link again.",
                )))
            }
        };
        store(&link).map_err(|_| Step::Failed(UNAVAILABLE))?;
        log("linked");
        Ok(link)
    }

    async fn mine(&mut self, gql: &mut Client, mut link: Link) -> End {
        let mut ledger = Ledger::open(&link.user_id, today());
        let mut schedule = Schedule::default();
        let mut earnings = Earnings::default();
        let mut jobs = Jobs::new();
        let mut channel_jobs = Jobs::new();
        let mut rotation = None;
        let (check_targets, checks) = watch(Vec::new());
        let (watch_targets, playback) = watch(Vec::new());
        let mut tick = now();
        let mut message = "";
        let mut refresh_hold = None;
        let mut unsaved = false;
        let mut write_retry = None;
        let mut write_retries = WRITE_RETRIES.into_iter();
        let mut authorizing = false;
        let mut auth_due = now();
        let mut auth_delay = ROUND;
        let mut generation = 0;
        let mut version_checked = false;
        let mut preparing = false;
        let mut publish = true;
        let mut heartbeat = now();
        loop {
            let next_day = ledger.roll(today());
            let plan = self.plan.get();
            let rotating = matches!(plan, Plan::Rotation(_));
            if rotating != rotation.is_some() || next_day {
                channel_jobs = Jobs::new();
                let keep = match &plan {
                    Plan::Fixed { visible, .. } => visible,
                    Plan::Rotation(candidates) => candidates,
                };
                schedule.sync(&[], keep);
                earnings = Earnings::default();
                rotation = rotating.then(Rotation::default);
                publish = true;
            }
            match plan {
                Plan::Fixed {
                    visible,
                    checks,
                    selected,
                    watching,
                } => {
                    schedule.sync(&checks, &visible);
                    earnings.sync(&selected, &watching);
                    check_targets.set(checks);
                    watch_targets.set(watching);
                }
                Plan::Rotation(candidates) => {
                    let seats = rotation.as_mut().unwrap().sync(&candidates, &ledger, now());
                    publish |= seats != checks.peek();
                    schedule.sync(&seats, &candidates);
                    earnings.sync(&seats, &seats);
                    check_targets.set(seats.clone());
                    watch_targets.set(seats);
                }
            }
            let last_error = ledger.error;
            ledger.save();
            if publish || ledger.error != last_error || now() - heartbeat >= HEARTBEAT {
                heartbeat = now();
                self.publish(View {
                    phase: Phase::Active,
                    message: if unsaved { UNAVAILABLE } else { message },
                    code: String::new(),
                    history: ledger.history().into_iter().flatten().cloned().collect(),
                    summaries: ledger.channels().cloned().unwrap_or_default(),
                    storage_error: ledger.error,
                    channels: schedule
                        .tracks
                        .iter()
                        .map(|(login, track)| (login.clone(), track.tally.clone()))
                        .collect(),
                    accrual: earnings
                        .channels
                        .iter()
                        .map(|(login, accrual)| (login.clone(), accrual.earning.clone()))
                        .collect(),
                });
            }
            publish = true;
            let event = select_biased! {
                _ = self.account.changed().fuse() => {
                    if self.account.get().as_deref() != Some(link.user_id.as_str()) {
                        return End::Account;
                    }
                    if unsaved {
                        write_retries = WRITE_RETRIES.into_iter();
                        Event::Persist
                    } else {
                        continue;
                    }
                },
                control = self.controls.select_next_some() => match control {
                    Control::Unlink => return End::Unlinked,
                    Control::Retry if unsaved => {
                        write_retries = WRITE_RETRIES.into_iter();
                        write_retry = Some(now());
                        Event::Persist
                    }
                    Control::Clear => {
                        ledger.clear();
                        continue;
                    }
                    _ => continue,
                },
                _ = self.plan.changed().fuse() => continue,
                event = jobs.select_next_some() => event,
                event = channel_jobs.select_next_some() => event,
                _ = async {
                    match write_retry {
                        Some(due) => until(due).await,
                        None => std::future::pending().await,
                    }
                }.fuse() => Event::Persist,
                _ = until(tick).fuse() => {
                    tick = now() + ROUND;
                    Event::Tick
                }
            };
            if matches!(event, Event::Channel { .. } | Event::Accrued { .. })
                && today() != ledger.date()
            {
                continue;
            }
            match event {
                Event::Version(new) => {
                    *gql = new;
                    message = "";
                    preparing = false;
                }
                Event::Rotated(updated) => {
                    link = updated;
                    generation += 1;
                    unsaved = !persist_refresh(&link);
                    write_retries = WRITE_RETRIES.into_iter();
                    write_retry = if unsaved {
                        write_retries.next().map(|delay| now() + delay)
                    } else {
                        None
                    };
                    if !unsaved {
                        drop(refresh_hold.take());
                    }
                    jobs.push(confirm_rotation(gql.clone(), link.clone()).boxed_local());
                }
                Event::Persist => {
                    unsaved = !persist_refresh(&link);
                    write_retry = if unsaved {
                        write_retries.next().map(|delay| now() + delay)
                    } else {
                        None
                    };
                    if write_retry.is_none() {
                        drop(refresh_hold.take());
                    }
                }
                Event::Auth(result) => {
                    authorizing = false;
                    if !unsaved {
                        drop(refresh_hold.take());
                    }
                    match result {
                        Ok(()) => {
                            let validated_rotation = std::mem::take(&mut link.needs_validation);
                            auth_delay = ROUND;
                            auth_due = now();
                            message = "";
                            for track in schedule.tracks.values_mut().filter(|track| {
                                validated_rotation
                                    && track.tally.status == reason(&Fault::Unauthorized)
                            }) {
                                track.checked = None;
                                track.tally.status = msg("Authorization updated. Queued to retry");
                            }
                        }
                        Err(Fault::Unauthorized) => return End::Expired,
                        Err(_) => {
                            auth_due = now() + auth_delay;
                            auth_delay = (auth_delay * 2).min(RECHECK);
                            message = msg(
                                "Could not confirm authorization. The next check will try again.",
                            );
                        }
                    }
                }
                Event::Channel {
                    login,
                    started,
                    epoch,
                    result,
                } => {
                    if !checks.peek().contains(&login) {
                        continue;
                    }
                    let Some(track) = schedule.tracks.get(&login) else {
                        continue;
                    };
                    if track.checked != Some(started) {
                        continue;
                    }
                    let before = track.tally.claimed;
                    if matches!(result, Err(Fault::Unauthorized))
                        && !authorizing
                        && !unsaved
                        && now() >= auth_due
                        && epoch == generation
                        && {
                            refresh_hold = RestartHold::acquire().ok();
                            refresh_hold.is_some()
                        }
                    {
                        authorizing = true;
                        message = msg("Confirming points authorization…");
                        jobs.push(authorize(gql.clone(), link.clone()).boxed_local());
                    }
                    let request = schedule.complete(&mut ledger, &login, result);
                    if let Some(tally) = schedule.tracks.get(&login).map(|track| &track.tally) {
                        if tally.claimed > before {
                            if let Some(rotation) = &mut rotation {
                                rotation.claimed(&login, &ledger, now());
                            }
                            self.board
                                .claimed
                                .borrow_mut()
                                .push(if tally.name.is_empty() {
                                    login.clone()
                                } else {
                                    tally.name.clone()
                                });
                        }
                    }
                    if let Some(request) = request {
                        if link.needs_validation {
                            schedule.defer_claim(&login);
                            continue;
                        }
                        channel_jobs.push(
                            check(
                                gql.clone(),
                                link.clone(),
                                checks.clone(),
                                login,
                                started,
                                generation,
                                Check::Claim(request),
                            )
                            .boxed_local(),
                        );
                    }
                }
                Event::Accrued {
                    login,
                    epoch,
                    state,
                    result,
                } => {
                    if matches!(result, Err(Fault::Unauthorized))
                        && !authorizing
                        && !unsaved
                        && now() >= auth_due
                        && epoch == generation
                        && {
                            refresh_hold = RestartHold::acquire().ok();
                            refresh_hold.is_some()
                        }
                    {
                        authorizing = true;
                        message = msg("Confirming points authorization…");
                        jobs.push(authorize(gql.clone(), link.clone()).boxed_local());
                    }
                    earnings.complete(&login, state, result);
                }
                Event::Tick => {
                    if link.needs_validation {
                        if !authorizing && now() >= auth_due {
                            if unsaved {
                                authorizing = true;
                                jobs.push(
                                    confirm_rotation(gql.clone(), link.clone()).boxed_local(),
                                );
                            } else if let Ok(hold) = RestartHold::acquire() {
                                refresh_hold = Some(hold);
                                authorizing = true;
                                jobs.push(authorize(gql.clone(), link.clone()).boxed_local());
                            }
                        }
                        publish = false;
                        continue;
                    }

                    if schedule.tracks.is_empty() && playback.peek().is_empty() {
                        publish = false;
                        continue;
                    }
                    if !version_checked {
                        version_checked = true;
                        preparing = true;
                        let mut client = gql.clone();
                        jobs.push(
                            async move {
                                timeout(3_000, client.refresh_version()).await;
                                Event::Version(client)
                            }
                            .boxed_local(),
                        );
                        message = msg("Preparing to check…");
                        continue;
                    }
                    if preparing {
                        publish = false;
                        continue;
                    }
                    let started = now();
                    let playing = playback.peek();
                    let watching = earnings.take(&playing, started);
                    let batch = schedule.take(started);
                    publish = !batch.is_empty()
                        || !watching.is_empty()
                        || !message.is_empty()
                        || ledger.error;
                    for (login, state) in watching {
                        channel_jobs.push(
                            accrue(
                                gql.clone(),
                                link.clone(),
                                playback.clone(),
                                login,
                                generation,
                                state,
                            )
                            .boxed_local(),
                        );
                    }
                    for login in batch {
                        let tally = &schedule.tracks[&login].tally;
                        let named = (!tally.name.is_empty()).then(|| tally.id.clone());
                        channel_jobs.push(
                            check(
                                gql.clone(),
                                link.clone(),
                                checks.clone(),
                                login,
                                started,
                                generation,
                                Check::Context(named),
                            )
                            .boxed_local(),
                        );
                    }
                }
            }
        }
    }
}

struct Request {
    channel: String,
    claim: String,
    amount: Option<u64>,
}

enum Check {
    Context(Option<String>),
    Claim(Request),
}

enum Outcome {
    Context(Context),
    Claimed(Option<u64>),
}

enum Event {
    Tick,
    Version(Client),
    Auth(Result<(), Fault>),
    Rotated(Link),
    Persist,
    Channel {
        login: String,
        started: u64,
        epoch: u64,
        result: Result<Outcome, Fault>,
    },
    Accrued {
        login: String,
        epoch: u64,
        state: Watching,
        result: Result<Progress, Fault>,
    },
}

type Jobs = FuturesUnordered<LocalBoxFuture<'static, Event>>;

async fn authorize(gql: Client, mut link: Link) -> Event {
    match gql.validate(&link).await {
        Ok(()) => Event::Auth(Ok(())),
        Err(Fault::Unauthorized) => {
            if !link.can_refresh() {
                log("refresh_rejected_missing_token");
                return Event::Auth(Err(Fault::Unauthorized));
            }
            log("refresh_started");
            match gql.refresh(&mut link).await {
                Ok(()) => Event::Rotated(link),
                Err(Fault::Unauthorized) => {
                    log("refresh_rejected_invalid_grant");
                    Event::Auth(Err(Fault::Unauthorized))
                }
                Err(error) => Event::Auth(Err(error)),
            }
        }
        Err(error) => Event::Auth(Err(error)),
    }
}

async fn confirm_rotation(gql: Client, candidate: Link) -> Event {
    Event::Auth(gql.validate(&candidate).await.map_err(|_| Fault::Invalid))
}

fn persist_refresh(link: &Link) -> bool {
    if store(link).is_ok() {
        log("refresh_persisted");
        true
    } else {
        log("refresh_persist_failed");
        false
    }
}

async fn check(
    gql: Client,
    link: Link,
    mut playing: Receiver<Vec<String>>,
    login: String,
    started: u64,
    epoch: u64,
    request: Check,
) -> Event {
    let result = {
        let deadline = now() + TIMEOUT;
        let work = async {
            match request {
                Check::Claim(request) => {
                    let amount = gql.claim(&link, &request.channel, &request.claim).await?;
                    Ok(Outcome::Claimed(amount.or(request.amount)))
                }
                Check::Context(named) => {
                    let mut context = gql.context(&link, &login).await?.ok_or(Fault::Invalid)?;
                    if context.name.is_empty()
                        && named.as_ref() != Some(&context.channel_id)
                        && now() + 1_000 < deadline
                    {
                        if let Some(Ok(name)) =
                            timeout(1_000, gql.channel_name(&link, &context.channel_id)).await
                        {
                            context.name = name;
                        }
                    }
                    Ok(Outcome::Context(context))
                }
            }
        };
        let mut gone = pin!(playing.wait_for(|logins| !logins.contains(&login)).fuse());
        let mut work = pin!(timeout(TIMEOUT, work).fuse());
        select_biased! {
            _ = gone => Err(Fault::Offline),
            result = work => result.filter(|_| now() < deadline).unwrap_or(Err(Fault::Timeout)),
        }
    };
    Event::Channel {
        login,
        started,
        epoch,
        result,
    }
}

async fn accrue(
    gql: Client,
    link: Link,
    mut playback: Receiver<Vec<String>>,
    login: String,
    epoch: u64,
    mut state: Watching,
) -> Event {
    let result = {
        let mut gone = pin!(playback.wait_for(|logins| !logins.contains(&login)).fuse());
        let mut work = pin!(timeout(TIMEOUT * 3, gql.accrue(&link, &login, &mut state)).fuse());
        select_biased! {
            _ = gone => Err(Fault::Offline),
            result = work => result.unwrap_or(Err(Fault::Timeout)),
        }
    };
    Event::Accrued {
        login,
        epoch,
        state,
        result,
    }
}

#[derive(Default)]
struct Accrual {
    earning: Earning,
    state: Option<Watching>,
    started: Option<u64>,
}

#[derive(Default)]
struct Earnings {
    channels: HashMap<String, Accrual>,
}

impl Earnings {
    fn sync(&mut self, selected: &[String], playing: &[String]) {
        let selected = &selected[..selected.len().min(ACCRUE_LIMIT)];
        self.channels.retain(|login, _| selected.contains(login));
        for login in selected {
            let accrual = self
                .channels
                .entry(login.clone())
                .or_insert_with(|| Accrual {
                    state: Some(Watching::default()),
                    ..Default::default()
                });
            if !playing.contains(login) {
                accrual.earning.status = msg("Waiting for playback");
            } else if accrual.earning.status == msg("Waiting for playback")
                || accrual.earning.status.is_empty()
            {
                accrual.earning.status = msg("preparing");
            }
        }
    }

    fn take(&mut self, playing: &[String], now: u64) -> Vec<(String, Watching)> {
        let mut batch = Vec::new();
        for (login, accrual) in &mut self.channels {
            if playing.contains(login) && due(accrual.started, now, ACCRUE_EVERY) {
                if let Some(state) = accrual.state.take() {
                    accrual.started = Some(now);
                    batch.push((login.clone(), state));
                }
            }
        }
        batch
    }

    fn complete(&mut self, login: &str, state: Watching, result: Result<Progress, Fault>) {
        let Some(accrual) = self.channels.get_mut(login) else {
            return;
        };
        accrual.state = Some(state);
        accrual.earning.status = match result {
            Ok(progress) => {
                accrual.earning.segments += progress.segments as u64;
                accrual.earning.reports += u32::from(progress.reported);
                if progress.live {
                    msg("Accruing")
                } else {
                    msg("Channel offline")
                }
            }
            Err(Fault::Offline) => msg("Stream source expired. Fetching a new one"),
            Err(fault) => reason(&fault),
        };
    }
}

fn reason(fault: &Fault) -> &'static str {
    match fault {
        Fault::Timeout => msg("Connection timed out"),
        Fault::Unauthorized => msg("Authorization denied"),
        Fault::Limited => msg("Too many requests"),
        Fault::Denied => msg("The platform rejected the request"),
        Fault::Outdated => msg("The interface changed. Check for updates"),
        Fault::Network => msg("Network or service error"),
        Fault::Invalid => msg("Incomplete response or claim unconfirmed"),
        Fault::Offline => msg("Playback stopped"),
    }
}

#[derive(Default)]
struct Schedule {
    tracks: HashMap<String, Track>,
    paused: HashMap<String, Track>,
    pending_claims: HashMap<String, u64>,
    queue: VecDeque<String>,
}

impl Schedule {
    fn sync(&mut self, playing: &[String], visible: &[String]) {
        self.paused.retain(|login, _| visible.contains(login));
        for (login, mut track) in self.tracks.extract_if(|login, _| !playing.contains(login)) {
            if visible.contains(&login) {
                if track.pending.take().is_some() {
                    track.tally.status = msg("Playback interrupted. Queued to retry");
                }
                self.paused.insert(login, track);
            }
        }
        self.queue.retain(|login| self.tracks.contains_key(login));
        for login in playing {
            if !self.tracks.contains_key(login) {
                self.tracks
                    .insert(login.clone(), self.paused.remove(login).unwrap_or_default());
                self.queue.push_back(login.clone());
            }
        }
    }

    fn take(&mut self, now: u64) -> Vec<String> {
        let mut batch = Vec::new();
        let busy = self
            .tracks
            .values()
            .filter(|track| track.pending.is_some())
            .count();
        for _ in 0..self.queue.len() {
            if busy + batch.len() >= PARALLEL {
                break;
            }
            let Some(login) = self.queue.pop_front() else {
                break;
            };
            if let Some(track) = self.tracks.get_mut(&login) {
                if track.pending.is_none() && due(track.checked, now, RECHECK) {
                    track.checked = Some(now);
                    track.pending = Some(String::new());
                    track.tally.status = msg("Checking for rewards");
                    batch.push(login.clone());
                }
            }
            self.queue.push_back(login);
        }
        batch
    }

    fn defer_claim(&mut self, login: &str) {
        if let Some(track) = self.tracks.get_mut(login) {
            if let Some(id) = track.pending.take() {
                self.pending_claims.remove(&id);
            }
            track.checked = None;
            track.tally.status = msg("Confirming points authorization…");
        }
    }

    fn complete(
        &mut self,
        ledger: &mut Ledger,
        login: &str,
        result: Result<Outcome, Fault>,
    ) -> Option<Request> {
        let elapsed = now();
        let now = stamp();
        let track = self.tracks.get_mut(login)?;
        let pending = track.pending.take()?;
        let tally = &mut track.tally;
        if !pending.is_empty() {
            if !matches!(result, Err(Fault::Timeout)) {
                self.pending_claims.remove(&pending);
            }
            ledger.observe(&tally.id, login, &tally.name, None, now);
        }
        match result {
            Ok(Outcome::Context(context)) => {
                if tally.id != context.channel_id {
                    tally.name.clear();
                    tally.balance = ledger
                        .channels()
                        .and_then(|channels| channels.get(&context.channel_id))
                        .and_then(|item| item.balance);
                    tally.credited = false;
                    tally.claimed = 0;
                }
                tally.id = context.channel_id;
                if !context.name.is_empty() {
                    tally.name = context.name;
                }
                tally.credited |= tally
                    .balance
                    .zip(context.balance)
                    .is_some_and(|(before, after)| after > before);
                tally.balance = context.balance.or(tally.balance);
                if ledger.unreadable {
                    tally.status = msg("History cannot be read. Claiming is paused");
                    return None;
                }
                if ledger.full(&tally.id) {
                    tally.status = msg("Today's history is full. Claiming is paused");
                    return None;
                }
                ledger.observe(&tally.id, login, &tally.name, context.balance, now);
                let Some(claim) = context.claim else {
                    tally.status = msg("No reward");
                    return None;
                };
                let id = history::key(&tally.id, &claim);
                if ledger.duplicate(&id) {
                    tally.status = msg("Already claimed. Duplicate reward skipped");
                    return None;
                }
                let channel = tally.id.clone();
                self.pending_claims.retain(|_, until| *until > elapsed);
                if self.pending_claims.contains_key(&id) {
                    tally.status = msg("This reward is being claimed");
                    return None;
                }
                self.pending_claims.insert(id.clone(), elapsed + RECHECK);
                track.pending = Some(id);
                track.tally.status = msg("Claiming");
                return Some(Request {
                    channel,
                    claim,
                    amount: context.amount,
                });
            }
            Ok(Outcome::Claimed(amount)) => {
                if pending.is_empty() || ledger.duplicate(&pending) || ledger.full(&tally.id) {
                    return None;
                }
                ledger.record(&tally.id, pending, now, Ok(amount));
                tally.claimed += 1;
                tally.status = msg("Claimed");
            }
            Err(error) => {
                tally.status = reason(&error);
                if !pending.is_empty() {
                    ledger.record(&tally.id, pending, now, Err(tally.status));
                }
            }
        }
        None
    }
}


