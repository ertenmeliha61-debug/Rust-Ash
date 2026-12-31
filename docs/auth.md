# Signing in

`ash-auth` finds out who somebody is: with a password, with another service such as Google, with a token of an app, or
with an API key. The user then is the actor of all actions of the request, so what they may do is up to your policies.
Sessions, tokens and limits are in the store of `ash-store`, and work for several servers with [`ash-redis`](redis.md).

* [A complete example](#a-complete-example)
* [Routes](#routes)
* [Passwords](#passwords) and [mails for a new one](#mails-for-a-new-password)
* [Sessions of browsers](#sessions-of-browsers)
* [Tokens for apps](#tokens-for-apps) and [API keys](#api-keys)
* [Signing in with others](#signing-in-with-others)
* [What the extension adds](#what-the-extension-adds)
* [What is guaranteed](#what-is-guaranteed)
* [What is not supported](#what-is-not-supported)

## A complete example

```rust,no_run
use ash::prelude::*;
use ash_api::Expose;
use ash_auth::{ApiKeys, Auth, AuthRoutes, Identities};
use ash_messages::Mail;
use ash_server::Server;

resource! {
    pub User, domain: Accounts, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Auth, Expose];
    api { actions [:read] }

    auth {
        password identity: :email, accept: [:name]
        reset mail: ash_auth::mail(send_token)
        oauth :google, client_id: "GOOGLE_CLIENT_ID", client_secret: "GOOGLE_CLIENT_SECRET", fields: [name: "name"]
        oauth :github, client_id: "GITHUB_CLIENT_ID", client_secret: "GITHUB_CLIENT_SECRET", fields: [name: "login"]
    }
    attributes {
        uuid_primary_key :id
        attribute :email, :ci_string, public?: true, allow_nil?: false
        attribute :name, :string, public?: true
    }
    identities { identity :unique_email, [:email], pre_check_with: Accounts }
    actions { defaults [:read, update: [:name]] }
    policies { policy action_type([:read, :update]) { authorize_if expr(id == ^actor(:id)) } }
}
resource! {
    pub ApiKey, domain: Accounts, data_layer: Ets, extensions: [ApiKeys, Expose];
    api { actions [:mine, :issue, :revoke] }
}
resource! { pub Identity, domain: Accounts, data_layer: Ets, extensions: [Identities]; }
domain! { pub Accounts; resources { resource User  resource ApiKey  resource Identity } }

fn send_token(user: &Record, token: &str) -> ash::Result<()> {
    let link = format!("https://shop.example/new-password#{token}");
    ash_messages::send(Mail::to(user.value("email").to_string()).subject("Your new password").text(link))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = ash_auth::Settings::new().address("https://shop.example/auth").error_page("/sign-in");
    let auth = AuthRoutes::new([Accounts::domain()], options)?;
    let app = axum::Router::new().nest("/auth", auth.router()).layer(auth.layer());
    Server::new(&ash_server::Settings::load()?).router(app).run().await?;
    Ok(())
}
```

`auth.layer()` goes around all routes that need to know the actor, such as those of `ash-rest`. It reads the user for
every request with a cookie, token or key, so leave out what is the same for everybody, such as files. The address with
which users sign in has to be unique, and should be a `:ci_string`, so that `Ada@example.com` and `ada@example.com` are
the same. `pre_check_with` is only for `Ets`. All three resources have to be in the same domain.

Use [`ash-server`](server.md) around it, or do the same yourself. It refuses requests from [pages of other
sites](server.md#pages-of-other-sites) that come with the cookie, and tells the address of the client, without which the
limits can not tell clients apart. Its setting `session_cookie` should be `__Host-session`, which is
`auth.cookie_name()`.

## Routes

Requests and answers are JSON. Errors look like those of the other interfaces, `{"errors": [{"code", "message",
"field"}]}`.

| Route | Input | Answer |
| --- | --- | --- |
| `POST /register` | `email`, `password`, and what `accept` has | 201 `{"user"}` and the cookie |
| `POST /sign-in` | `email`, `password` | 200 `{"user"}` and the cookie, or 401 `wrong_credentials` |
| `GET /me` | | 200 `{"user"}`, or 401 `unauthenticated` |
| `POST /sign-out` | | 204. Only this session ends |
| `POST /sign-out-everywhere` | | 204. All sessions and tokens of the user end |
| `POST /password/change` | `current_password`, `password` | 204. All other sessions and tokens end |
| `POST /password/forgot` | `email` | 202, whether there is such a user or not |
| `POST /password/reset` | `token`, `password` | 204. All sessions and tokens end |
| `POST /token` | `email`, `password` | 200 `{"access_token", "token_type", "expires_in", "refresh_token"}` |
| `POST /token/refresh` | `refresh_token` | the same with new tokens |
| `GET /oauth/{provider}?return_to=/orders` | | 303 to the other service |
| `GET /oauth/{provider}/callback` | | 303 to `return_to`, with the cookie |

`email` is whatever `identity` is. The `user` has the public fields that the user may read about themselves, or only the
key when no policy allows it. The routes call the actions without asking policies, because they are the check.

## Passwords

| Option of `password` | Default | Meaning |
| --- | --- | --- |
| `identity` | `:email` | The attribute that users sign in with |
| `min_length` | 8 | 128 is always the most. There are no other rules |
| `tries` | 10 | In 15 minutes, for one account from one address on the network |
| `accept` | none | More attributes of new users |
| `memory`, `passes` | 19456 KiB, 2 | Of Argon2id, as OWASP recommends. Less than what it recommends is an error |

* When `memory` or `passes` change, the next sign-in of each user stores a new hash. Sessions go on.
* Further limits hold for one address on the network (100 tries in 15 minutes, 30 new accounts and 30 mails per hour),
  and for one account from everywhere (100 tries in 15 minutes, 5 mails per hour). The answer is 429 with `Retry-After`.
* `read_action :active` in the section `auth` names a read action that finds the users who can sign in. Whoever it does
  not find is signed out with the next request.

### Mails for a new password

`reset mail: ash_auth::mail(function)` turns it on. The function gets the user and a token, and sends a mail with a link
to a page of yours, which calls `/password/reset`. The token works once, for an hour, and only as long as the password
and the address stay the same.

* Put the token behind a `#`, so that it is not in logs and not sent on to other sites.
* Write the address of your site into the program. The one in the request can be made up.
* Send the mail at once, not with a queue: a queue would keep the token. The function has a thread of its own, so nobody
  waits for it.

## Sessions of browsers

The cookie `__Host-session` has 256 random bits, and is `HttpOnly`, `Secure` and `SameSite=Lax`. The store only has a
hash of it. Every sign-in begins a new session.

| `ash_auth::Settings` | Default | Meaning |
| --- | --- | --- |
| `session_time(idle, most)` | 7 and 30 days | When a session ends: without a request, and in any case |
| `token_time(access, refresh)` | 15 minutes and 30 days | The same for the tokens of apps |
| `cookie(name)` | `session` | The name behind `__Host-` |
| `development()` | off | Cookies without `Secure` and `__Host-`, for a computer without HTTPS |
| `address(url)` | none | Where the routes are, needed for `oauth` |
| `error_page(path)` | none | Where browsers go when they could not sign in with another service, with `?error=code` |
| `secret(name, value)` | the environment | A `client_id` or `client_secret` from elsewhere |

Actions find the session as `context[:shared][:session_id]`. It is a hash, with which nobody can sign in.

## Tokens for apps

An app sends `Authorization: Bearer at_..`. The access token works for 15 minutes, and the refresh token once, for two
new tokens. When a refresh token comes a second time, somebody has a copy of it, and the session ends for both. So an
app has to store the new one before it goes on, and should not refresh twice at the same time. Call `/token/refresh`
without the old access token.

They are random texts in the store, and not JWTs. A JWT works until it expires, also when the user has signed out, has
another password or is gone, and it needs a key that has to be kept secret and be replaced. Here the user is read for
every request anyway, so a JWT would save nothing.

## API keys

A resource with the extension `ApiKeys` keeps the keys of users for programs of theirs. `issue` returns the `key` once,
such as `ak_h3J..`. After that, only the `prefix` is known to recognise it, and its SHA-256. `mine` and `revoke` are
only about keys of the actor. Programs send `Authorization: Bearer ak_..`, or `x-api-key`.

* `expires_at` is optional, and `last_used_at` is right to the minute.
* The actor is the user. Policies can tell the difference with `context[:shared][:api_key_id]`.
* A key can not be used to issue another one.
* Keys go on when the password changes. `revoke` ends them.

## Signing in with others

Register `https://shop.example/auth/oauth/google/callback` at the service, and link to `/auth/oauth/google`. `:google`
and `:github` are known. Others that have OpenID Connect need their addresses. They have to use HTTPS, and accept the
secret in the form (`client_secret_post`):

```text
oauth :company, title: "Example Inc.", client_id: "COMPANY_ID", client_secret: "COMPANY_SECRET",
    authorize_url: "https://id.example.com/authorize", token_url: "https://id.example.com/token",
    user_url: "https://id.example.com/userinfo"
```

`fields: [name: "name"]` fills attributes of new users with what the service knows. Accounts at other services are
records of the resource with the extension `Identities`. Delete them together with their user.

| The account at the service | What happens |
| --- | --- |
| is known | Its user signs in |
| is new, and its address is verified | It is linked to the user with this address, or to a new one |
| is new, and its address is not verified | It is refused with 422 |

Anybody can register with the address of somebody else. So when nobody has shown yet that the address of a user is
theirs, the password, the sessions and the API keys of that user are gone once its owner signs in with another service,
or sets a password with a mail. The owner can always set a new password with a mail.

## What the extension adds

`Auth` adds the attributes `hashed_password` and `confirmed_identity`, which are private and sensitive, and in a
database only read by the sign-in itself. With PostgreSQL they are part of the next migration. The actions are
`register_with_password`, `sign_in_with_password`, `change_password`, `request_password_reset`,
`reset_password_with_token`, and private ones for other services. Call them from Rust like any other, for example to
create the first user:

```rust,ignore
let input = map! { email: "ada@example.com", password: password };
ash::create_input(User, input, opts! { action: "register_with_password", authorize: false })?;
```

They can be exposed in `api`, and then need policies. `sign_in_with_password` only returns the user there. A cookie or
tokens only come from the routes.

## What is guaranteed

* A wrong password and an unknown address have the same answer, after the same work.
* The store and the database have no password, token, key or session id that could be used.
* A session or token ends with the next request when it is signed out, when the password changes in any way, or when the
  user is gone.
* When the store does not work, nobody is taken for somebody else: requests with a session get 503.
* `return_to` only leads to a path of the same site.

## What is not supported

* Users with tenants, and several kinds of users in one `AuthRoutes`.
* Confirming addresses at registration. `/register` therefore tells when an address is taken.
* A second factor, passkeys, and links by mail that sign in.
* Services that only have SAML, or that answer with a `POST` (`form_post`), such as Apple. ID tokens are not read; who
  it is comes from `user_url`.
