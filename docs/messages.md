# Mail, chat and webhooks

`ash-messages` tells people and other systems what has happened, and hears what other systems tell:

* [Mail](#mail) over SMTP, with [templates](#templates-in-several-languages) in several languages
* [Sending later](#sending-later), in a job
* [Chat](#chat) with Slack
* [Webhooks that go out](#webhooks-that-go-out), signed as in [Standard Webhooks](https://www.standardwebhooks.com)
* [Webhooks that come in](#webhooks-that-come-in), from Stripe, GitHub, Slack and others

## A complete example

A shop sends a mail for each order, and hears from Stripe when it is paid:

```rust,no_run
use ash::prelude::*;
use ash_messages::{Mail, Mails, Smtp, Template, Webhooks, send_mail};
use serde_json::json;
use std::sync::LazyLock;

static BOUGHT: LazyLock<Template> = LazyLock::new(|| {
    Template::folder("mails", "bought", "en").expect("the texts of the mails are there")
});

resource! {
    pub Order, domain: Shop, data_layer: Ets, extensions: [Mails, Webhooks];
    webhooks {
        receive :paid, path: "/stripe", scheme: :stripe, secret: "STRIPE_SECRET", events: ["invoice.paid"]
    }
    attributes {
        uuid_primary_key :id
        attribute :email, :string, allow_nil?: false
        attribute :language, :string, default: "en"
    }
    actions {
        create :buy {
            accept [:email, :language]
            change send_mail(|_, order| {
                let language = order.value("language").to_string();
                let values = json!({"id": order.value("id").to_string()});
                Mail::to(order.value("email").to_string()).template(&BOUGHT, &language, &values)
            })
        }
        action :paid {
            argument :payload, :map, allow_nil?: false
            run |input, _| {
                println!("{}", input.get_argument("payload"));
                Ok(())
            }
        }
    }
}
domain! { pub Shop; resources { resource Order } }

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ash_messages::set_mailer(Smtp::new(&std::env::var("SMTP_URL")?)?, "Shop <shop@example.com>");
    let app = axum::Router::new().nest("/webhooks", ash_messages::webhooks([Shop::domain()])?);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    Ok(axum::serve(listener, app).await?)
}
```

The extension `Mails` only shows the mail in Ash Studio. The change works without it.

## Mail

`Mail::to(address)` begins one, and `subject`, `text`, `html`, `attach`, `and_to`, `cc`, `bcc`, `from` and `reply_to` add the rest.
`ash_messages::send(mail)?` blocks until the mail server has accepted it. How that is done is decided once, when the program
starts, together with the usual sender:

| | |
| --- | --- |
| `Smtp::new(url)?` | A mail server: `smtps://user:password@smtp.example.com`, or `smtp://user:password@smtp.example.com:587?tls=required` for STARTTLS. A password without encryption is refused |
| `Outbox::new()` | Keeps them in memory. `outbox.mails()` has them, for tests |
| `Folder::new(path)` | Writes `.eml` files, which programs for mail can open |
| Your own `Mailer` | For services with an API. Call them with [`ash-remote`](remote.md) |

`change send_mail(|changeset, record| ..)` makes a mail when an action has succeeded. With a queue, it is a job in the
transaction of the action. Without one, it is sent after the transaction, and an error is only in the log.

## Templates in several languages

A template has a text for each language, and an HTML version if you like. The first line of the text is the subject:

```text
{{name}}, your order {{order.number}} is paid

Hi {{name}},
{{#each order.items}}
- {{title}}: {{price}}
{{/each}}
{{#if note}}Note: {{note}}{{else}}Thank you.{{/if}}
```

`Template::folder("mails", "paid", "en")?` reads `mails/paid.en.txt`, `mails/paid.en.html`, `mails/paid.zh-TW.txt` and so on.
To have them in the program, use `Template::new("en").language("en", include_str!("paid.en.txt"), None)?`.

* `ko-KR` finds `ko`, `zh-HK` and `zh-Hant` find `zh-TW`, and `zh-SG` finds `zh-CN`. Whoever has no language of their own gets
  the fallback, here `en`.
* In HTML, every value is escaped, and there is no way around it. Put attributes in quotes, and do not use an address from
  others in a `href`: escaping does not make `javascript:` harmless.
* A name without a value is an error, so that nobody gets a mail with holes. `null` is empty.

## Sending later

`deliver_later(mail)?`, `Webhook::send_later` and `Slack::send_later` add a job that calls an action of the resource
`ash_messages::Delivery`. They need a queue, such as the one of `ash-jobs`, whose worker has to know the domain
`ash_messages::Messages`. Without a queue they are errors. The job is tried again when it fails, so a message can arrive twice, always
with the same `Message-ID` or `webhook-id`.

The queue keeps everything that is needed until then: the text of the mail, and the secret of a webhook. When these must not be
there, write an action that gets an id, reads the rest from your own table and calls `send`, and run that one later.

## Chat

```rust,no_run
# fn main() -> ash::Result<()> {
let url = std::env::var("SLACK_WEBHOOK").unwrap_or_default();
ash_messages::Slack::webhook(&url).send("The import is done.")?;
# Ok(())
# }
```

A text can not mention `@channel` or hide a link, whoever wrote it. `send_message` takes the JSON of Slack as it is.

## Webhooks that go out

```rust,no_run
use ash_messages::Webhook;
# use serde_json::json;
# fn main() -> ash::Result<()> {
# let customer_url = "";
let secret = Webhook::new_secret(); // Keep it, and show it to the customer.
Webhook::new(customer_url, &secret).send("order.paid", &json!({"order": 12}))?;
# Ok(())
# }
```

The customer gets `{"type": "order.paid", "timestamp": "..", "data": {"order": 12}}` with the headers `webhook-id`,
`webhook-timestamp` and `webhook-signature`, and can check them with the
[libraries of Standard Webhooks](https://github.com/standard-webhooks/standard-webhooks). Only addresses in the public internet
are called, and redirects are not followed, see [addresses from users](remote.md#addresses-from-users).

## Webhooks that come in

`receive :action` says which generic action hears it. It needs an argument `payload` for the JSON. When it has the arguments
`event` and `event_id`, it gets the type of the event and what makes it unique.

| Option | |
| --- | --- |
| `path` | Below the place where the router is nested |
| `scheme` | `:standard`, `:github`, `:stripe` or `:slack` |
| `secret` | The name of the variable of the environment that has the secret. `Incoming::new(..).secret(name, value)` gives it another way |
| `events` | Only these. All others are answered with 200, and nothing happens |
| `later?` | Answers with 202 at once, and calls the action in a job |

| Answer | |
| --- | --- |
| 200, 202 | It was handled, or was handled before, or is none of the `events` |
| 401 | The signature is missing or wrong, or is more than 5 minutes old |
| 409 | The same message is being handled right now |
| 400, 413 | It is not JSON, or has more than 1 MB, see `Incoming::max_size` |
| 422, 429, 503, 500 | The action has failed. The reason is only in the log. The message is accepted when it comes again |

Nobody is signed in when another system calls, so the policies of the action are not asked: the signature decides.

### What is guaranteed

* A message that was handled is not handled again for 3 days, by any server that shares the
  [store](../crates/ash-store/src/lib.rs). The store in memory is for a single process.
* When a server stops between the end of the action and its note in the store, the message is handled again. When that must not
  happen, keep the `event_id` in your own table, with an identity.
* GitHub does not sign when it has sent something. So somebody who has recorded a message could send it again after these 3 days.

## What is not supported

* Webhooks with something else than JSON, such as the slash commands and buttons of Slack.
* Keys that sign mails (DKIM): the mail server does that.
* Mails that come in, and what happened to a mail after the mail server has accepted it.
* Text messages (SMS) and push notifications. Call their services with `ash-remote`.
