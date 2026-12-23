use casterwall_plugin::{clock, http, timer, Request, Value};
use std::{
    cell::RefCell,
    collections::HashMap,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    task::{Context, Poll, Wake, Waker},
};

pub struct Reply {
    pub status: u16,
    pub body: String,
    pub location: Option<String>,
    pub date: Option<String>,
}

enum Call {
    Waiting(Option<Waker>),
    Done(Option<Reply>),
}

struct Nap {
    deadline: u64,
    fired: bool,
    waker: Option<Waker>,
}

#[derive(Default)]
struct Reactor {
    next: u64,
    calls: HashMap<u64, Call>,
    naps: HashMap<u64, Nap>,
    armed: Option<(u64, u64)>,
}

thread_local! {
    static REACTOR: RefCell<Reactor> = RefCell::new(Reactor::default());
}



fn fresh() -> u64 {
    REACTOR.with(|reactor| {
        let mut reactor = reactor.borrow_mut();
        reactor.next += 1;
        reactor.next
    })
}

pub fn now() -> u64 {
    clock().elapsed
}

pub struct Fetch(Option<u64>);

pub fn fetch(request: &Request) -> Fetch {
    let id = fresh();
    if http(id, request).is_err() {
        return Fetch(None);
    }
    REACTOR.with(|reactor| reactor.borrow_mut().calls.insert(id, Call::Waiting(None)));
    Fetch(Some(id))
}

impl Future for Fetch {
    type Output = Option<Reply>;

    fn poll(self: Pin<&mut Self>, context: &mut Context) -> Poll<Self::Output> {
        let Some(id) = self.0 else {
            return Poll::Ready(None);
        };
        REACTOR.with(|reactor| {
            let mut reactor = reactor.borrow_mut();
            match reactor.calls.get_mut(&id) {
                Some(Call::Done(reply)) => Poll::Ready(reply.take()),
                Some(Call::Waiting(waker)) => {
                    *waker = Some(context.waker().clone());
                    Poll::Pending
                }
                None => Poll::Ready(None),
            }
        })
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            REACTOR.with(|reactor| reactor.borrow_mut().calls.remove(&id));
        }
    }
}

pub struct Sleep(u64);

pub fn until(deadline: u64) -> Sleep {
    let id = fresh();
    let fired = deadline <= now();
    REACTOR.with(|reactor| {
        reactor.borrow_mut().naps.insert(
            id,
            Nap {
                deadline,
                fired,
                waker: None,
            },
        )
    });
    Sleep(id)
}

pub fn sleep(milliseconds: u64) -> Sleep {
    until(now() + milliseconds)
}

impl Future for Sleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context) -> Poll<()> {
        REACTOR.with(|reactor| {
            let mut reactor = reactor.borrow_mut();
            match reactor.naps.get_mut(&self.0) {
                Some(nap) if !nap.fired => {
                    nap.waker = Some(context.waker().clone());
                    Poll::Pending
                }
                _ => Poll::Ready(()),
            }
        })
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        REACTOR.with(|reactor| reactor.borrow_mut().naps.remove(&self.0));
    }
}

pub async fn timeout<T>(milliseconds: u64, work: impl Future<Output = T>) -> Option<T> {
    let work = std::pin::pin!(work);
    match futures::future::select(work, sleep(milliseconds)).await {
        futures::future::Either::Left((value, _)) => Some(value),
        futures::future::Either::Right(_) => None,
    }
}

pub fn deliver(event: &Value) -> bool {
    let id = event["id"].as_u64().unwrap_or(0);
    match event["event"].as_str() {
        Some("http") => {
            let reply = event["status"].as_u64().map(|status| Reply {
                status: status as u16,
                body: event["body"].as_str().unwrap_or_default().to_owned(),
                date: event["headers"]["date"].as_str().map(str::to_owned),
                location: event["headers"]["location"].as_str().map(str::to_owned),
            });
            REACTOR.with(|reactor| {
                if let Some(call) = reactor.borrow_mut().calls.get_mut(&id) {
                    if let Call::Waiting(Some(waker)) = std::mem::replace(call, Call::Done(reply)) {
                        waker.wake();
                    }
                }
            });
            true
        }
        Some("timer") => {
            let now = now();
            REACTOR.with(|reactor| {
                let mut reactor = reactor.borrow_mut();
                if reactor.armed.is_some_and(|(armed, _)| armed == id) {
                    reactor.armed = None;
                }
                for nap in reactor.naps.values_mut() {
                    if !nap.fired && nap.deadline <= now {
                        nap.fired = true;
                        if let Some(waker) = nap.waker.take() {
                            waker.wake();
                        }
                    }
                }
            });
            true
        }
        _ => false,
    }
}

pub fn arm() {
    let earliest = REACTOR.with(|reactor| {
        let reactor = reactor.borrow();
        let earliest = reactor
            .naps
            .values()
            .filter(|nap| !nap.fired)
            .map(|nap| nap.deadline)
            .min()?;
        reactor
            .armed
            .is_none_or(|(_, armed)| earliest < armed)
            .then_some(earliest)
    });
    if let Some(deadline) = earliest {
        let id = fresh();
        if timer(id, deadline.saturating_sub(now())).is_ok() {
            REACTOR.with(|reactor| reactor.borrow_mut().armed = Some((id, deadline)));
        }
    }
}

struct Flag(AtomicBool);

impl Wake for Flag {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub struct Runner {
    task: Option<Pin<Box<dyn Future<Output = ()>>>>,
    flag: Arc<Flag>,
}

impl Runner {
    pub fn new(task: impl Future<Output = ()> + 'static) -> Self {
        Self {
            task: Some(Box::pin(task)),
            flag: Arc::new(Flag(AtomicBool::new(true))),
        }
    }

    pub fn run(&mut self) {
        let waker = Waker::from(self.flag.clone());
        while self.flag.0.swap(false, Ordering::Relaxed) {
            if let Some(task) = &mut self.task {
                if task
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_ready()
                {
                    self.task = None;
                }
            }
        }
        arm();
    }
}

struct Shared<T> {
    value: T,
    version: u64,
    next: u64,
    wakers: HashMap<u64, Waker>,
}

pub struct Sender<T>(Rc<RefCell<Shared<T>>>);

pub struct Receiver<T> {
    shared: Rc<RefCell<Shared<T>>>,
    id: u64,
    seen: u64,
}

pub fn watch<T>(value: T) -> (Sender<T>, Receiver<T>) {
    let shared = Rc::new(RefCell::new(Shared {
        value,
        version: 0,
        next: 1,
        wakers: HashMap::new(),
    }));
    (
        Sender(shared.clone()),
        Receiver {
            shared,
            id: 0,
            seen: 0,
        },
    )
}

impl<T: PartialEq> Sender<T> {
    pub fn set(&self, value: T) {
        let mut shared = self.0.borrow_mut();
        if shared.value != value {
            shared.value = value;
            shared.version += 1;
            for (_, waker) in shared.wakers.drain() {
                waker.wake();
            }
        }
    }
}

impl<T> Clone for Receiver<T> {
    fn clone(&self) -> Self {
        let mut shared = self.shared.borrow_mut();
        shared.next += 1;
        Self {
            shared: self.shared.clone(),
            id: shared.next,
            seen: self.seen,
        }
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        self.shared.borrow_mut().wakers.remove(&self.id);
    }
}

impl<T: Clone> Receiver<T> {
    pub fn peek(&self) -> T {
        self.shared.borrow().value.clone()
    }

    pub fn get(&mut self) -> T {
        let shared = self.shared.borrow();
        self.seen = shared.version;
        shared.value.clone()
    }

    pub fn changed(&mut self) -> Changed<'_, T> {
        Changed(self)
    }

    pub async fn wait_for(&mut self, wanted: impl Fn(&T) -> bool) {
        loop {
            if wanted(&self.shared.borrow().value) {
                return;
            }
            self.changed().await;
        }
    }
}

pub struct Changed<'a, T>(&'a mut Receiver<T>);

impl<T> Future for Changed<'_, T> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context) -> Poll<()> {
        let receiver = &mut *self.0;
        let mut shared = receiver.shared.borrow_mut();
        if shared.version != receiver.seen {
            receiver.seen = shared.version;
            Poll::Ready(())
        } else {
            shared.wakers.insert(receiver.id, context.waker().clone());
            Poll::Pending
        }
    }
}
