pub const ACCRUE_LIMIT: usize = 2;
pub const SAVED: usize = 64;

pub fn valid(login: &str) -> bool {
    (1..=25).contains(&login.len())
        && login
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[derive(Default)]
pub struct Selection {
    channels: Vec<String>,
    visible: Vec<String>,
}

impl Selection {
    pub fn restore(&mut self, saved: &str) {
        let mut channels: Vec<String> = Vec::new();
        for login in saved.split_whitespace().filter(|login| valid(login)) {
            if channels.len() < SAVED && !channels.iter().any(|known| known == login) {
                channels.push(login.to_owned());
            }
        }
        self.channels = channels;
    }

    pub fn saved(&self) -> String {
        self.channels.join(" ")
    }

    pub fn display(&mut self, visible: Vec<String>) {
        self.visible = visible;
    }

    fn active(&self) -> Vec<String> {
        let shown: Vec<&String> = self
            .channels
            .iter()
            .filter(|login| self.visible.contains(login))
            .collect();
        shown[shown.len().saturating_sub(ACCRUE_LIMIT)..]
            .iter()
            .map(|login| (*login).clone())
            .collect()
    }

    pub fn accruing(&self) -> Vec<String> {
        let mut active = self.active();
        active.sort_unstable();
        active
    }

    pub fn toggle(&mut self, login: &str) {
        if !valid(login) {
            return;
        }
        let active = self.active();
        let stopping = active.iter().any(|known| known == login);
        let displaced = if stopping {
            &[][..]
        } else {
            &active[..(active.len() + 1).saturating_sub(ACCRUE_LIMIT)]
        };
        let mut next: Vec<String> = self
            .channels
            .iter()
            .filter(|known| *known != login && !displaced.contains(known))
            .cloned()
            .collect();
        if !stopping {
            next.push(login.to_owned());
        }
        while next.len() > SAVED {
            let hidden = next
                .iter()
                .position(|known| !self.visible.contains(known))
                .unwrap_or(0);
            next.remove(hidden);
        }
        self.channels = next;
    }
}


