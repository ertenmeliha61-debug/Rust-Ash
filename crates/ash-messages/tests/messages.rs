use ash::describe::{FeatureKind, Place};
use ash::later::{Later, Queue, set_queue};
use ash::prelude::*;
use ash::{AshError, ErrorKind, Result};
use ash_messages::{
    Incoming, Mail, Mails, Outbox, Slack, Template, Webhook, Webhooks, deliver_later, send,
    send_mail, set_mailer,
};
use ash_remote::{Answer, Asked, Remote};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use parking_lot::Mutex;
use serde_json::{Value as Json, json};
use std::path::Path;
use std::sync::{Arc, LazyLock};
use tower::ServiceExt;

static RECEIVED: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);

resource! {
    pub Order, domain: Shop, data_layer: Ets, extensions: [Webhooks, Mails], authorizers: [PolicyAuthorizer];
    webhooks {
        receive :paid, path: "/partner", scheme: :standard, secret: "PARTNER_SECRET",
            events: ["order.paid", "order.broken"]
        receive :paid_later, path: "/later", scheme: :standard, secret: "PARTNER_SECRET", later?: true
    }
    attributes { uuid_primary_key :id  attribute :email, :string }
    actions {
        create :buy {
            accept [:email]
            change send_mail(|_, order| Ok(Mail::to(order.value("email").to_string()).subject("Bought")))
        }
        action :paid {
            argument :payload, :map, allow_nil?: false
            argument :event, :string
            argument :event_id, :string
            run |input, _| {
                let text = |name: &str| input.get_argument(name).to_string();
                RECEIVED.lock().push((text("event"), input.get_argument("payload").to_json()["data"].to_string()));
                match text("event").as_str() {
                    "order.broken" => Err(AshError::unavailable("the warehouse does not answer")),
                    _ => Ok(()),
                }
            }
        }
        action :paid_later { argument :payload, :map  run |_, _| Ok(()) }
    }
    policies { policy action_type(:create) { authorize_if always() } }
}
domain! { pub Shop; resources { resource Order } }

static OUTBOX: LazyLock<Outbox> = LazyLock::new(|| {
    let outbox = Outbox::new();
    set_mailer(outbox.clone(), "Shop <shop@example.com>");
    outbox
});
fn mails_to(address: &str) -> Vec<Mail> {
    OUTBOX.mails().into_iter().filter(|mail| mail.to == [address]).collect()
}

#[test]
fn mails_speak_the_language_of_the_reader() {
    let _ = &*OUTBOX;
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mails");
    let paid = Template::folder(folder, "paid", "en").unwrap();
    let values = json!({
        "name": "<Ada & \"Co\">\r\nBcc: evil@example.com",
        "order": {"number": 7, "items": [{"title": "Tea <3"}, {"title": "Cup"}]},
        "note": null,
    });
    let mail =
        |language| Mail::to("reader@example.com").template(&paid, language, &values).unwrap();
    let korean = mail("ko-KR");
    assert!(
        korean.subject.ends_with("님, 주문 7의 결제가 완료되었습니다") && korean.html.is_none()
    );

    // Nobody has written it in Japanese.
    let english = mail("ja").attach("영수증.pdf", "application/pdf", b"%PDF-");
    let text = english.text.as_deref().unwrap();
    assert!(text.contains("- Tea <3 for <Ada &") && text.ends_with("No note.\n"), "{text}");
    let html = english.html.as_deref().unwrap();
    assert!(html.contains("<p title=\"&lt;Ada &amp; &quot;Co&quot;&gt;"), "{html}");
    assert!(html.contains("<li>Tea &lt;3</li><li>Cup</li>"), "{html}");

    send(english.bcc("boss@example.com")).unwrap();
    let sent = &mails_to("reader@example.com")[0];
    let eml = String::from_utf8(sent.eml("Shop <shop@example.com>").unwrap()).unwrap();
    assert!(eml.contains("\r\nFrom: Shop <shop@example.com>\r\n"), "{eml}");
    let headers = eml.split("\r\n\r\n").next().unwrap();
    assert!(!headers.contains("\r\nBcc:") && !eml.contains("boss@example.com"), "{eml}");
    assert!(!format!("{sent:?}").contains("reader"));

    let error = paid.fill("en", &json!({"name": "Ada"})).unwrap_err();
    assert!(
        error.to_string().contains("`{{order.number}}` of the template has no value"),
        "{error}"
    );
    assert!(Template::new("en").language("en", "{{#if a}}", None).is_err());
    assert!(send(Mail::to("nobody")).unwrap_err().to_string().contains("not a valid address"));
}

/// Sends the message that was given to `ash-remote` to our own router.
async fn deliver(router: &Router, path: &str, asked: &Asked) -> (u16, Json) {
    let mut request = Request::post(path);
    for name in ["webhook-id", "webhook-timestamp", "webhook-signature"] {
        request = request.header(name, asked.header(name).unwrap());
    }
    let request = request.body(Body::from(asked.body.clone())).unwrap();
    let answer = router.clone().oneshot(request).await.unwrap();
    let status = answer.status().as_u16();
    let body = to_bytes(answer.into_body(), 10_000).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[derive(Default)]
struct Jobs(Mutex<Vec<Later>>);
impl Queue for Jobs {
    fn add(&self, later: Later) -> Result<String> {
        let mut jobs = self.0.lock();
        jobs.push(later);
        Ok(jobs.len().to_string())
    }
}
impl Jobs {
    /// Runs all jobs like `ash-jobs`, which keeps the input as JSON, and asks no policies without an actor.
    fn run(&self) -> Vec<Atom> {
        let jobs = std::mem::take(&mut *self.0.lock());
        let run = |job: Later| {
            let input = Value::from(Value::from(job.input).to_json()).as_map().unwrap().clone();
            let opts = opts! { authorize: false };
            let input = ActionInput::for_action(job.resource, job.action, input, opts.clone());
            ash::run_action(input, opts).unwrap();
            job.action
        };
        jobs.into_iter().map(run).collect()
    }
}

/// Everything that uses the network or the queue, because there is only one of each in a process.
#[tokio::test]
async fn webhooks_go_out_and_come_in_and_things_are_sent_later() {
    let network = Remote::fake("webhooks", |_| Answer::new(204));
    let secret = Webhook::new_secret();
    let partner = Webhook::new("https://partner.example/hook", &secret);
    let router =
        Incoming::new([Shop::domain()]).secret("PARTNER_SECRET", &secret).router().unwrap();

    // What we sign, we accept, but only once.
    partner.send("order.paid", &json!({"order": 1})).unwrap();
    let paid = network.asked().remove(0);
    assert_eq!(
        (&paid.json()["type"], &paid.json()["data"]),
        (&json!("order.paid"), &json!({"order": 1}))
    );
    assert_eq!(deliver(&router, "/partner", &paid).await, (200, json!({"result": "done"})));
    assert_eq!(deliver(&router, "/partner", &paid).await, (200, json!({"result": "repeated"})));
    assert_eq!(*RECEIVED.lock(), [("order.paid".to_owned(), "{\"order\":1}".to_owned())]);

    let mut changed = paid.clone();
    changed.body.push(b' ');
    assert_eq!(deliver(&router, "/partner", &changed).await.0, 401);
    partner.send("order.shipped", &json!({})).unwrap();
    let ignored = deliver(&router, "/partner", &network.asked()[1]).await;
    assert_eq!(ignored, (200, json!({"result": "ignored"})));

    // What has failed can come again.
    partner.send("order.broken", &json!({})).unwrap();
    for _ in 0..2 {
        assert_eq!(deliver(&router, "/partner", &network.asked()[2]).await.0, 503);
    }
    assert_eq!(RECEIVED.lock().len(), 3);
    let error = Incoming::new([Shop::domain()]).router().unwrap_err();
    assert!(error.to_string().contains("set the variable `PARTNER_SECRET`"), "{error}");

    // Without a queue, the mail of an action is sent right after it.
    let _ = &*OUTBOX;
    let buy = |email: &str| {
        ash::create_input(Order::resource(), map! { email: email }, opts! { action: "buy" })
    };
    buy("at-once@example.com").unwrap();
    assert_eq!(mails_to("at-once@example.com").len(), 1);

    let jobs = Arc::new(Jobs::default());
    assert_eq!(
        deliver_later(Mail::to("a@example.com")).unwrap_err().kind(),
        ErrorKind::InvalidUsage
    );
    set_queue(jobs.clone());
    buy("later@example.com").unwrap();
    assert!(buy("no address").is_err());
    let mail =
        Mail::to("job@example.com").subject("Later").attach("a.bin", "application/x-a", [0, 255]);
    deliver_later(mail.clone()).unwrap();
    partner.send_later("order.paid", &json!({"text": " ä "})).unwrap();
    Slack::webhook("https://chat.example/s3cret").send_later("<!channel> Hi").unwrap();
    assert_eq!(deliver(&router, "/later", &paid).await, (202, json!({"result": "accepted"})));
    assert!(mails_to("job@example.com").is_empty() && network.asked().len() == 3);

    let chat = Remote::fake("slack", |_| Answer::new(200));
    let ran = jobs.run();
    assert_eq!(ran, ["send", "send", "send_webhook", "send_chat", "paid_later"].map(Atom::new));
    assert_eq!((mails_to("later@example.com").len(), mails_to("job@example.com")), (1, vec![mail]));
    assert_eq!(chat.asked()[0].json(), json!({"text": "&lt;!channel&gt; Hi"}));
    let sent = network.asked().pop().unwrap();
    assert_eq!(sent.json()["data"], json!({"text": " ä "}));
    assert_eq!(deliver(&router, "/partner", &sent).await.0, 200);
}

#[test]
fn people_can_see_it() {
    Order::resource().verify().unwrap();
    let of = |name: &str| {
        let action = Order::resource().action(name).unwrap();
        let extensions = Order::resource().extensions().into_iter();
        let all = extensions.map(|extension| extension.describe_action(Order::resource(), action));
        all.fold((vec![], vec![]), |(mut features, mut triggers), described| {
            features.extend(described.features);
            triggers.extend(described.triggers);
            (features, triggers)
        })
    };
    let mail = &of("buy").0[0];
    assert_eq!((mail.kind, mail.place), (FeatureKind::Mail, Place::Committed));
    let webhook = &of("paid").1[0];
    assert_eq!(webhook.code.as_deref(), Some("/partner"));
    assert_eq!(webhook.title.text("zh-TW"), "收到其他系統的事件時");
    assert!(webhook.notes[0].text("en").contains("checked with PARTNER_SECRET"));
    assert_eq!(webhook.notes[2].text("ko"), "처리하는 이벤트: order.paid, order.broken");
}
