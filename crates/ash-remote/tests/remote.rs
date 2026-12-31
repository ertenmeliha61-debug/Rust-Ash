use ash::ErrorKind;
use ash_remote::{Answer, Remote};
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

/// Gives one answer after the other, and the requests that it got.
fn server(answers: impl IntoIterator<Item = &'static str>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let answers: Vec<_> = answers.into_iter().collect();
    let (sender, requests) = channel();
    thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = sender.send(read_request(&mut stream));
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    (address, requests)
}
fn read_request(stream: &mut TcpStream) -> String {
    let mut request = vec![];
    let mut byte = [0];
    while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 {
        request.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&request).to_ascii_lowercase();
    let length = head.split("content-length: ").nth(1).and_then(|rest| rest.lines().next());
    let mut body = vec![0; length.map_or(0, |length| length.parse().unwrap())];
    stream.read_exact(&mut body).unwrap();
    request.extend(body);
    String::from_utf8(request).unwrap()
}
const OK: &str =
    "HTTP/1.1 200 OK\r\nX-Id: 7\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"id\":\"c1\"}";
const BUSY: &str =
    "HTTP/1.1 503 Busy\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const REFUSED: &str =
    "HTTP/1.1 402 No\r\nContent-Length: 13\r\nConnection: close\r\n\r\n{\"code\":\"no\"}";

#[test]
fn calls_arrive_and_are_repeated() {
    let (address, requests) = server([BUSY, OK, BUSY, OK, OK]);
    let bank = Remote::new("bank", &format!("{address}/v1/")).retries(2);
    let call = bank.post("/charges").query("for", "Ada & Co").bearer("t0ken").idempotency_key("k1");
    let answer = call.json(&json!({"amount": 12})).unwrap().send().unwrap();
    assert_eq!((answer.status(), answer.header("x-id")), (200, Some("7")));
    assert_eq!(answer.json().unwrap(), json!({"id": "c1"}));
    for _ in 0..2 {
        let request = requests.recv().unwrap();
        assert!(
            request.starts_with("POST /v1/charges?for=Ada%20%26%20Co HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(request.to_lowercase().contains("authorization: bearer t0ken\r\n"));
        assert!(request.ends_with("\r\n\r\n{\"amount\":12}"));
    }

    // Nobody knows whether a POST did something.
    let error = bank.post("charges").form([("a", "ü 1")]).send().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UNAVAILABLE);
    assert_eq!(Answer::of(&error).unwrap().status(), 503);
    assert!(requests.recv().unwrap().ends_with("\r\n\r\na=%C3%BC%201"));

    let sent = bank.put("/file").stream("text/plain", 5, || Ok(&b"hello"[..])).open().unwrap();
    assert_eq!(sent.length(), Some(11));
    assert_eq!(std::io::read_to_string(sent).unwrap(), "{\"id\":\"c1\"}");
    assert!(requests.recv().unwrap().ends_with("\r\n\r\nhello"));
}

#[test]
fn errors_tell_no_secrets() {
    let (address, _requests) = server([REFUSED, REFUSED]);
    let bank = Remote::new("bank", &address);
    let call = || bank.get("/s3cret").query("key", "s3cret").bearer("s3cret").header("x", "s3cret");
    let error = call().send().unwrap_err();
    let answer = Answer::of(&error).unwrap();
    assert_eq!((answer.status(), answer.json().unwrap()), (402, json!({"code": "no"})));
    assert!(error.to_string().contains("`bank` has answered GET with the status 402"), "{error}");
    assert_eq!(call().any_status().send().unwrap().status(), 402);

    // The server is gone now.
    let unreachable = call().send().unwrap_err();
    assert_eq!(unreachable.kind(), ErrorKind::UNAVAILABLE);
    let invalid = call().header("x", "s3cret\n").send().unwrap_err();
    let elsewhere = bank.get("https://evil.example/s3cret").send().unwrap_err();
    for error in [error, unreachable, invalid, elsewhere] {
        assert!(!format!("{error} {error:?}").contains("s3cret"), "{error:?}");
    }
    assert!(!format!("{:?} {bank:?}", call()).contains("s3cret"));
}

#[test]
fn a_system_that_does_not_work_is_left_alone() {
    let (address, requests) = server([BUSY, BUSY, OK]);
    let bank = Remote::new("bank", &address).pause_after(2, Duration::from_millis(300));
    for _ in 0..2 {
        bank.get("/").send().unwrap_err();
    }
    let error = bank.get("/").send().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UNAVAILABLE);
    assert!(error.to_string().contains("several times in a row") && Answer::of(&error).is_none());
    assert_eq!(requests.try_iter().count(), 2);
    thread::sleep(Duration::from_millis(350));
    bank.get("/").send().unwrap();
}

#[test]
fn time_and_size_have_limits() {
    let (address, _requests) = server([OK]);
    let error = Remote::new("bank", &address).max_size(10).get("/").send().unwrap_err();
    assert!(error.to_string().contains("more than 10 bytes"), "{error}");

    // It accepts connections, and never answers.
    let silent = Arc::new(TcpListener::bind("127.0.0.1:0").unwrap());
    let address = format!("http://{}", silent.local_addr().unwrap());
    let bank = Remote::new("bank", &address).timeout(Duration::from_millis(200)).retries(5);
    let start = Instant::now();
    let error = bank.get("/").send().unwrap_err();
    assert!(error.to_string().contains("no answer in time"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn addresses_of_users_have_to_be_public() {
    let (address, requests) = server([OK]);
    let port = address.rsplit(':').next().unwrap();
    let hooks = Remote::anywhere("hooks");
    let local =
        [address.clone(), format!("http://localhost:{port}"), format!("http://[::1]:{port}")];
    for url in local {
        let error = hooks.post(&url).send().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidArgument);
        assert!(error.to_string().contains("has to be public"), "{error}");
    }
    hooks.get("file:///etc/passwd").send().unwrap_err();
    assert_eq!(requests.try_iter().count(), 0);
}
