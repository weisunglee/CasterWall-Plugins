use std::{
    alloc::{alloc, dealloc, Layout},
    collections::HashMap,
    fmt::Display,
};

pub use serde_json::{json, Value};

pub const API: u32 = 1;

pub trait Plugin {
    fn event(&mut self, event: &Value);
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "cw")]
extern "C" {
    fn host(at: *const u8, length: usize) -> u64;
}

#[cfg(not(target_arch = "wasm32"))]
pub mod testing {
    use super::Value;
    use std::cell::{Cell, RefCell};

    thread_local! {
        pub(crate) static SENT: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
        pub(crate) static CLOCK: Cell<u64> = const { Cell::new(0) };
        pub(crate) static OFFSET: Cell<i32> = const { Cell::new(0) };
        pub(crate) static RANDOM: Cell<u8> = const { Cell::new(0) };
        pub(crate) static SECRET: RefCell<Option<String>> = const { RefCell::new(None) };
        pub(crate) static DATA: RefCell<Vec<(String, Value)>> = const { RefCell::new(Vec::new()) };
        pub(crate) static REFUSED: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn offset(minutes: i32) {
        OFFSET.with(|offset| offset.set(minutes));
    }

    pub fn refuse(op: &str, error: Option<&str>) {
        REFUSED.with(|refused| {
            let mut refused = refused.borrow_mut();
            refused.retain(|(known, _)| known != op);
            if let Some(error) = error {
                refused.push((op.to_owned(), error.to_owned()));
            }
        });
    }

    pub fn secret() -> Option<String> {
        SECRET.with(|secret| secret.borrow().clone())
    }

    pub fn stored(key: &str) -> Value {
        DATA.with(|data| {
            data.borrow()
                .iter()
                .find(|(known, _)| known == key)
                .map_or(Value::Null, |(_, value)| value.clone())
        })
    }

    pub fn sent() -> Vec<Value> {
        SENT.with(|sent| sent.take())
    }

    pub fn advance(milliseconds: u64) {
        CLOCK.with(|clock| clock.set(clock.get() + milliseconds));
    }
}

fn layout(length: usize) -> Layout {
    Layout::array::<u8>(length.max(1)).expect("buffer size")
}

#[unsafe(no_mangle)]
pub extern "C" fn cw_alloc(length: usize) -> *mut u8 {
    unsafe { alloc(layout(length)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cw_free(at: *mut u8, length: usize) {
    if !at.is_null() {
        dealloc(at, layout(length));
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn call(request: &Value) -> Value {
    testing::SENT.with(|sent| sent.borrow_mut().push(request.clone()));
    let op = request["op"].as_str().unwrap_or_default();
    let specific = match op {
        "secret" => request["action"]
            .as_str()
            .map(|action| format!("secret.{action}")),
        "timer" if request["replace"] == true => Some("timer.replace".into()),
        "restart_hold" if request["active"] == true => Some("restart_hold.acquire".into()),
        _ => None,
    };
    let refused = testing::REFUSED.with(|refused| {
        refused
            .borrow()
            .iter()
            .find(|(known, _)| known == op || specific.as_ref() == Some(known))
            .map(|(_, error)| error.clone())
    });
    if let Some(error) = refused {
        return json!({"error": error});
    }
    let key = request["key"].as_str().unwrap_or_default();
    match op {
        "clock" => {
            let now = testing::CLOCK.with(|clock| clock.get());
            json!({"elapsed": now, "unix": now, "offset": testing::OFFSET.with(|offset| offset.get())})
        }
        "random" => {
            let count = request["bytes"].as_u64().unwrap_or(0) as usize;
            let seed = testing::RANDOM.with(|random| {
                random.set(random.get().wrapping_add(1));
                random.get()
            });
            json!({"hex": format!("{seed:02x}").repeat(count)})
        }
        "secret" => testing::SECRET.with(|secret| {
            let mut secret = secret.borrow_mut();
            match request["action"].as_str() {
                Some("write") => *secret = request["value"].as_str().map(str::to_owned),
                Some("clear") => *secret = None,
                _ => return json!({"value": *secret}),
            }
            json!({"value": null})
        }),
        "store" => testing::DATA.with(|data| {
            let mut data = data.borrow_mut();
            data.retain(|(known, _)| known != key);
            if !request["value"].is_null() {
                data.push((key.to_owned(), request["value"].clone()));
            }
            json!({})
        }),
        "load" => json!({"value": testing::stored(key)}),
        _ => json!({}),
    }
}

#[cfg(target_arch = "wasm32")]
pub fn call(request: &Value) -> Value {
    let text = request.to_string();
    let packed = unsafe { host(text.as_ptr(), text.len()) };
    let (at, length) = (
        (packed >> 32) as usize as *mut u8,
        (packed & 0xffff_ffff) as usize,
    );
    if at.is_null() {
        return Value::Null;
    }
    let reply = serde_json::from_slice(unsafe { std::slice::from_raw_parts(at, length) });
    unsafe { cw_free(at, length) };
    reply.unwrap_or(Value::Null)
}

fn outcome(reply: Value) -> Result<(), String> {
    match reply["error"].as_str() {
        Some(error) => Err(error.to_owned()),
        None => Ok(()),
    }
}

pub fn log(text: &str) {
    call(&json!({"op":"log","text":text}));
}

pub struct RestartHold(bool);

impl RestartHold {
    pub fn acquire() -> Result<Self, String> {
        match outcome(call(&json!({"op":"restart_hold","active":true}))) {
            Ok(()) => Ok(Self(true)),
            Err(error) if error == "unsupported" => Ok(Self(false)),
            Err(error) => Err(error),
        }
    }
}

impl Drop for RestartHold {
    fn drop(&mut self) {
        if self.0 {
            call(&json!({"op":"restart_hold","active":false}));
        }
    }
}

pub fn status(text: &str) {
    call(&json!({"op":"status","text":text}));
}

pub fn timer(id: u64, milliseconds: u64) -> Result<(), String> {
    outcome(call(&json!({"op":"timer","id":id,"ms":milliseconds})))
}

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Option<&'a str>,
}

pub fn http(id: u64, request: &Request) -> Result<(), String> {
    let headers: serde_json::Map<String, Value> = request
        .headers
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Value::from(*value)))
        .collect();
    outcome(call(&json!({
        "op": "http",
        "id": id,
        "method": request.method,
        "url": request.url,
        "headers": headers,
        "body": request.body,
    })))
}

pub struct Clock {
    pub elapsed: u64,
    pub unix: u64,
    pub offset: i32,
}

pub fn clock() -> Clock {
    let reply = call(&json!({"op":"clock"}));
    Clock {
        elapsed: reply["elapsed"].as_u64().unwrap_or(0),
        unix: reply["unix"].as_u64().unwrap_or(0),
        offset: reply["offset"].as_i64().unwrap_or(0) as i32,
    }
}

pub fn random(bytes: usize) -> Result<String, String> {
    let mut reply = call(&json!({"op":"random","bytes":bytes}));
    match reply["hex"].take() {
        Value::String(hex) => Ok(hex),
        _ => Err(reply["error"].as_str().unwrap_or("request").to_owned()),
    }
}

pub fn set(key: &str, value: &Value) -> Result<(), String> {
    outcome(call(&json!({"op":"set","key":key,"value":value})))
}

pub fn store(key: &str, value: &Value) -> Result<(), String> {
    outcome(call(&json!({"op":"store","key":key,"value":value})))
}

pub fn load(key: &str) -> Value {
    call(&json!({"op":"load","key":key}))["value"].take()
}

pub fn secret() -> Result<Option<String>, String> {
    let mut reply = call(&json!({"op":"secret","action":"read"}));
    let value = reply["value"].take();
    match (reply["error"].as_str(), value) {
        (Some(error), _) => Err(error.to_owned()),
        (None, Value::String(value)) => Ok(Some(value)),
        (None, _) => Ok(None),
    }
}

pub fn keep(secret: &str) -> Result<(), String> {
    outcome(call(
        &json!({"op":"secret","action":"write","value":secret}),
    ))
}

pub fn forget() -> Result<(), String> {
    outcome(call(&json!({"op":"secret","action":"clear"})))
}

pub fn open(url: &str) -> Result<(), String> {
    outcome(call(&json!({"op":"open","url":url})))
}

pub fn notify(text: &str, tag: Option<&str>) -> Result<(), String> {
    outcome(call(&json!({"op":"notify","text":text,"tag":tag})))
}

pub fn tiles(icon: &str, items: &Value) -> Result<(), String> {
    outcome(call(&json!({"op":"tiles","icon":icon,"items":items})))
}

pub fn panel(rows: &Value) -> Result<(), String> {
    outcome(call(&json!({"op":"panel","rows":rows})))
}

pub fn playlists(source: Option<(&str, &str)>) -> Result<(), String> {
    outcome(call(&match source {
        Some((player, platform)) => {
            json!({"op":"playlists","on":true,"player":player,"platform":platform})
        }
        None => json!({"op":"playlists","on":false}),
    }))
}

pub fn alternate(id: u64, player: &str, platform: &str) -> Result<(), String> {
    outcome(call(
        &json!({"op":"alternate","id":id,"player":player,"platform":platform}),
    ))
}

pub fn serve(id: u64, alternate: bool, drop: &[usize], report: &[String]) -> Result<(), String> {
    outcome(call(&json!({
        "op": "serve",
        "id": id,
        "from": if alternate { "alternate" } else { "current" },
        "drop": drop,
        "report": report,
    })))
}

pub fn socket(id: u64, url: &str) -> Result<(), String> {
    outcome(call(&json!({"op":"socket","id":id,"url":url})))
}

pub fn send(id: u64, text: &str) -> Result<(), String> {
    outcome(call(&json!({"op":"send","id":id,"text":text})))
}

pub fn close(id: u64) -> Result<(), String> {
    outcome(call(&json!({"op":"close","id":id})))
}

pub fn say(channel: &str, text: &str) -> Result<(), String> {
    outcome(call(&json!({"op":"say","channel":channel,"text":text})))
}

pub fn wall(command: &Value) -> Result<(), String> {
    outcome(call(&json!({"op":"wall","command":command})))
}

#[derive(Default)]
pub struct Catalog(HashMap<String, String>);

impl Catalog {
    pub fn pick(locale: &str, catalogs: &[(&str, &str)]) -> Self {
        catalogs
            .iter()
            .find(|(tag, _)| *tag == locale)
            .and_then(|(_, json)| serde_json::from_str(json).ok())
            .map(Self)
            .unwrap_or_default()
    }

    pub fn tr<'a>(&'a self, text: &'a str) -> &'a str {
        self.0.get(text).map_or(text, String::as_str)
    }

    pub fn fmt(&self, text: &str, values: &[&dyn Display]) -> String {
        let mut out = self.tr(text).to_owned();
        for (name, value) in ('a'..='z').zip(values) {
            out = out.replace(&format!("{{{name}}}"), &value.to_string());
        }
        out
    }
}

pub unsafe fn dispatch<P: Plugin>(plugin: &mut P, at: *const u8, length: usize) -> u64 {
    let bytes = std::slice::from_raw_parts(at, length);
    if let Ok(event) = serde_json::from_slice::<Value>(bytes) {
        plugin.event(&event);
    }
    0
}

#[macro_export]
macro_rules! register {
    ($plugin:ty) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn cw_event(at: *const u8, length: usize) -> u64 {
            ::std::thread_local! {
                static PLUGIN: ::std::cell::RefCell<$plugin> =
                    ::std::cell::RefCell::new(<$plugin as ::std::default::Default>::default());
            }
            PLUGIN.with(|plugin| unsafe { $crate::dispatch(&mut *plugin.borrow_mut(), at, length) })
        }
    };
}

pub fn supports(start: &Value, feature: &str) -> bool {
    start["features"]
        .as_array()
        .is_some_and(|features| features.iter().any(|v| v == feature))
}

