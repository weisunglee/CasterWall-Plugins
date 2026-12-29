use casterwall_plugin::{call, json, register, Plugin, Value};

#[derive(Default)]
struct Player;

fn seconds(text: &str) -> Option<u32> {
    if text.is_empty() {
        return Some(0);
    }
    let mut rest = text;
    let mut total = 0u32;
    for (unit, scale) in [('h', 3600), ('m', 60), ('s', 1)] {
        if let Some((digits, tail)) = rest.split_once(unit) {
            total = total.checked_add(digits.parse::<u32>().ok()?.checked_mul(scale)?)?;
            rest = tail;
        }
    }
    if rest == text {
        total = text.parse().ok()?
    } else if !rest.is_empty() {
        return None;
    }
    (total <= i32::MAX as u32).then_some(total)
}

impl Plugin for Player {
    fn event(&mut self, event: &Value) {
        if event["event"] == "start" {
            const READY: &str = "Ready for video links";
            casterwall_plugin::status(READY);
        }
        if event["event"] != "frame_link" {
            return;
        }
        let Some(id) = event["id"].as_str() else {
            return;
        };
        let start = event["time"].as_str().and_then(seconds).filter(|_| {
            id.len() == 11
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        });
        call(&json!({"op":"frame","ticket":event["ticket"],"start":start}));
    }
}

register!(Player);


