//! One connection over WebSocket.

use crate::protocol::{self, Request};
use crate::{FAREWELL, Realtime, closed};
use ash::http::RequestScope;
use ash_api::{ClientError, Problem, Watch};
use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{Interval, interval, sleep, timeout};

/// How many messages can wait for a slow client. After that its subscriptions wait, and do not look at what
/// happens in the meantime. When that is too much, they are told that they have missed something.
const WAITING: usize = 32;
/// The code for a connection that has reached its maximum age. This range is for applications.
const TOO_OLD: u16 = 4000;

/// Why a connection ends. `None` when the client has closed it, or is not there any more.
type End = Option<CloseFrame>;

struct Connection {
    realtime: Realtime,
    scope: RequestScope,
    socket: WebSocket,
    sender: mpsc::Sender<News>,
    receiver: mpsc::Receiver<News>,
    subscriptions: Vec<Subscription>,
    /// How many subscriptions there were.
    count: u64,
    /// How many calls are running, or have a result that was not sent yet.
    calls: usize,
    /// One for each subscription and call. They end with the connection.
    tasks: JoinSet<()>,
    /// Whether the client was heard since the last ping.
    is_alive: bool,
}
struct Subscription {
    id: String,
    /// Unlike the id, this is never used again.
    number: u64,
    task: AbortHandle,
}
/// A message from one of the tasks.
struct News {
    /// The number of the subscription. `None` for the result of a call.
    from: Option<u64>,
    text: String,
    is_last: bool,
}

pub(crate) async fn serve(realtime: Realtime, scope: RequestScope, socket: WebSocket) {
    let mut closing = realtime.closing.subscribe();
    let max_age = realtime.options.max_age;
    let (sender, receiver) = mpsc::channel(WAITING);
    let mut connection = Connection {
        realtime,
        scope,
        socket,
        sender,
        receiver,
        subscriptions: vec![],
        count: 0,
        calls: 0,
        tasks: JoinSet::new(),
        is_alive: true,
    };
    let end = tokio::select! {
        biased;
        () = closed(&mut closing) => frame(close_code::AWAY, "the server is shutting down"),
        () = sleep(max_age) => frame(TOO_OLD, "the connection is too old"),
        end = connection.run() => end,
    };
    let Connection { mut socket, tasks, .. } = connection;
    drop(tasks);
    let farewell = async {
        if let Some(frame) = end
            && socket.send(Message::Close(Some(frame))).await.is_err()
        {
            return;
        }
        // Until the client has confirmed it, or has got the confirmation. Hanging up earlier can make its
        // side throw away what it has not read yet.
        while let Some(Ok(_)) = socket.recv().await {}
    };
    let _ = timeout(FAREWELL, farewell).await;
}
fn frame(code: u16, reason: &'static str) -> End {
    Some(CloseFrame { code, reason: reason.into() })
}

impl Connection {
    async fn run(&mut self) -> End {
        let mut ping = interval(self.realtime.options.keep_alive.max(FAREWELL / 100));
        // The first one is at once.
        ping.tick().await;
        loop {
            if let Err(end) = self.step(&mut ping).await {
                return end;
            }
        }
    }
    async fn step(&mut self, ping: &mut Interval) -> Result<(), End> {
        tokio::select! {
            // An answer to a ping counts, also when it had to wait until something else was sent.
            biased;
            message = self.socket.recv() => match message {
                Some(Ok(message)) => {
                    self.is_alive = true;
                    self.hear(message).await
                }
                // axum only says in words what is wrong.
                Some(Err(error)) if error.to_string().contains("too long") => Err(too_large()),
                Some(Err(_)) => Err(frame(close_code::PROTOCOL, "this is not a WebSocket message")),
                None => Err(None),
            },
            _ = ping.tick() => {
                if !std::mem::take(&mut self.is_alive) {
                    return Err(None);
                }
                self.send(Message::Ping(Default::default())).await
            }
            Some(news) = self.receiver.recv() => self.tell(news).await,
            Some(done) = self.tasks.join_next() => match done {
                Err(error) if error.is_panic() => self.panicked(error).await,
                _ => Ok(()),
            },
        }
    }
    /// Sends a message, which can take a while when the client does not read. Nothing else happens in this
    /// time, so what the client sends has to wait as well.
    async fn send(&mut self, message: impl Into<Message>) -> Result<(), End> {
        let sending = self.socket.send(message.into());
        match timeout(self.realtime.options.keep_alive, sending).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(None),
            Err(_) => Err(frame(close_code::POLICY, "the client is too slow")),
        }
    }
    async fn refuse(&mut self, id: Option<&str>, error: ClientError) -> Result<(), End> {
        self.send(protocol::error(id, &error)).await
    }

    async fn hear(&mut self, message: Message) -> Result<(), End> {
        let text = match message {
            Message::Text(text) => text,
            Message::Binary(_) => return self.refuse(None, protocol::no_message()).await,
            Message::Close(_) => return Err(None),
            Message::Ping(_) | Message::Pong(_) => return Ok(()),
        };
        let options = self.realtime.options.clone();
        if text.len() > options.max_message_size {
            return Err(too_large());
        }
        match Request::read(&self.realtime.api, &self.scope, &text) {
            Err((id, error)) => self.refuse(id.as_deref(), error).await,
            Ok(Request::Ping { id }) => self.send(protocol::pong(id.as_deref())).await,
            Ok(Request::Unsubscribe { id }) => {
                match self.subscriptions.iter().position(|subscription| subscription.id == id) {
                    Some(index) => {
                        self.subscriptions.swap_remove(index).task.abort();
                        self.send(protocol::ended(&id)).await
                    }
                    None => self.refuse(Some(&id), ClientError::not_found()).await,
                }
            }
            Ok(Request::Subscribe { id, watch }) => {
                if self.subscriptions.iter().any(|subscription| subscription.id == id) {
                    let problem = Problem::new("id_in_use", "there is a subscription with this id");
                    return self.refuse(Some(&id), ClientError::invalid(problem)).await;
                }
                if self.subscriptions.len() >= options.max_subscriptions {
                    let problem = Problem::new("too_many_subscriptions", "end another one first");
                    return self.refuse(Some(&id), ClientError::invalid(problem)).await;
                }
                self.count += 1;
                let number = self.count;
                let (realtime, sender) = (self.realtime.clone(), self.sender.clone());
                let following = follow(realtime, watch, id.clone(), number, sender);
                let task = self.tasks.spawn(async move {
                    // An error only says that the connection has ended.
                    let _ = following.await;
                });
                self.subscriptions.push(Subscription { id, number, task });
                Ok(())
            }
            Ok(Request::Call { id, call }) => {
                if self.calls >= options.max_calls {
                    let problem =
                        Problem::new("too_many_calls", "wait for the result of another one");
                    return self.refuse(Some(&id), ClientError::invalid(problem)).await;
                }
                self.calls += 1;
                let (api, sender) = (self.realtime.api.clone(), self.sender.clone());
                self.tasks.spawn(async move {
                    let text = match api.call(call).await {
                        Ok(reply) => protocol::result(&id, reply),
                        Err(error) => protocol::error(Some(&id), &error),
                    };
                    let _ = sender.send(News { from: None, text, is_last: true }).await;
                });
                Ok(())
            }
        }
    }
    async fn tell(&mut self, news: News) -> Result<(), End> {
        match news.from {
            None => self.calls -= 1,
            Some(number) => {
                let mut all = self.subscriptions.iter();
                // It can be from before the client has ended the subscription.
                let Some(index) = all.position(|subscription| subscription.number == number) else {
                    return Ok(());
                };
                if news.is_last {
                    self.subscriptions.swap_remove(index);
                }
            }
        }
        self.send(news.text).await
    }
    /// Otherwise the client would wait for events forever.
    async fn panicked(&mut self, error: tokio::task::JoinError) -> Result<(), End> {
        let mut all = self.subscriptions.iter();
        let index = all.position(|subscription| subscription.task.id() == error.id());
        let Some(index) = index else { return Ok(()) };
        let id = self.subscriptions.swap_remove(index).id;
        self.refuse(Some(&id), ClientError::internal(error)).await?;
        self.send(protocol::ended(&id)).await
    }
}
fn too_large() -> End {
    frame(close_code::SIZE, "the message is too large")
}

/// The task of a subscription. Waits when the client is slow.
async fn follow(
    realtime: Realtime,
    watch: Watch,
    id: String,
    number: u64,
    sender: mpsc::Sender<News>,
) -> Result<(), mpsc::error::SendError<News>> {
    let send = |text, is_last| sender.send(News { from: Some(number), text, is_last });
    let (mut watching, mut events) = match realtime.begin(watch).await {
        Ok(begun) => begun,
        // It has never begun, so it does not end either.
        Err(error) => return send(protocol::error(Some(&id), &error), true).await,
    };
    send(protocol::subscribed(&id), false).await?;
    loop {
        for event in events {
            send(protocol::event(&id, event), false).await?;
        }
        events = match watching.next().await {
            Ok(events) => events,
            Err(error) => {
                send(protocol::error(Some(&id), &error), false).await?;
                return send(protocol::ended(&id), true).await;
            }
        };
    }
}
