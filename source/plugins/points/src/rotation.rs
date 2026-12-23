use crate::{accrual::ACCRUE_LIMIT, history::Ledger};

const YIELD_AFTER: u64 = 600_000;

#[derive(Default)]
pub struct Rotation {
    seats: Vec<Seat>,
    waiting: Vec<Candidate>,
}

struct Seat {
    login: String,
    since: u64,
}

struct Candidate {
    login: String,
    newcomer: bool,
    bypassed: usize,
}

impl Rotation {
    fn next(&mut self, ledger: &Ledger, now: u64) -> Option<Seat> {
        let index = self
            .waiting
            .iter()
            .enumerate()
            .min_by_key(|(_, candidate)| {
                let last = ledger.last_claim(&candidate.login);
                if candidate.bypassed >= self.waiting.len() + ACCRUE_LIMIT {
                    (0, None)
                } else if last.is_none() && candidate.newcomer {
                    (1, None)
                } else {
                    (2, last)
                }
            })?
            .0;
        let login = self.waiting.remove(index).login;
        for candidate in &mut self.waiting {
            candidate.bypassed += 1;
        }
        Some(Seat { login, since: now })
    }

    fn replace(&mut self, index: usize, ledger: &Ledger, now: u64) {
        if let Some(next) = self.next(ledger, now) {
            let previous = std::mem::replace(&mut self.seats[index], next);
            self.waiting.push(Candidate {
                login: previous.login,
                newcomer: false,
                bypassed: 0,
            });
        }
    }

    pub fn claimed(&mut self, login: &str, ledger: &Ledger, now: u64) {
        if let Some(index) = self.seats.iter().position(|seat| seat.login == login) {
            self.seats[index].since = now;
            self.replace(index, ledger, now);
        }
    }

    pub fn sync(&mut self, candidates: &[String], ledger: &Ledger, now: u64) -> Vec<String> {
        self.seats.retain(|seat| candidates.contains(&seat.login));
        self.waiting
            .retain(|entry| candidates.contains(&entry.login));
        for login in candidates {
            if !self.seats.iter().any(|seat| seat.login == *login)
                && !self.waiting.iter().any(|entry| entry.login == *login)
            {
                self.waiting.push(Candidate {
                    login: login.clone(),
                    newcomer: !ledger.seen_today(login),
                    bypassed: 0,
                });
            }
        }
        let opening = self.seats.is_empty();
        while self.seats.len() < ACCRUE_LIMIT {
            let Some(next) = self.next(ledger, now) else {
                break;
            };
            self.seats.push(next);
        }
        if opening {
            for entry in &mut self.waiting {
                entry.bypassed = 0;
                entry.newcomer = false;
            }
        }
        if !self.waiting.is_empty() {
            if let Some((index, _)) = self
                .seats
                .iter()
                .enumerate()
                .filter(|(_, seat)| now.saturating_sub(seat.since) >= YIELD_AFTER)
                .min_by_key(|(_, seat)| seat.since)
            {
                self.replace(index, ledger, now);
            }
        }
        self.seats.iter().map(|seat| seat.login.clone()).collect()
    }
}


