//! Keys for programs of users.

use crate::actions::as_system;
use crate::identity::companion;
use crate::token;
use crate::user::{Owner, shared};
use crate::words::labels;
use ash::describe::{ActionDescription, Feature, FeatureKind, Place, Said};
use ash::error::ErrorClass;
use ash::prelude::*;
use ash::resource::transformers::Transformer;
use ash::resource::{Extension, ResourceDsl};
use ash::{AshError, Atom, Result, UtcDateTime};
use std::time::Duration;

pub(crate) const PREFIX: &str = "ak_";

/// Makes a resource of yours the list of API keys. It adds the attributes and actions, and needs nothing but a place to
/// keep them:
///
/// ```
/// use ash::prelude::*;
///
/// resource! { pub ApiKey, domain: Accounts, data_layer: Ets, extensions: [ash_auth::ApiKeys]; }
/// domain! { pub Accounts; resources { resource ApiKey } }
/// # fn main() { assert!(ApiKey::resource().action("issue").is_some()); }
/// ```
///
/// It has to be in the domain of the users. Its public actions are only about the keys of the actor:
///
/// * `issue`: a new key, with a `name` and optionally `expires_at`. The result has the `key`, which nobody can see again.
/// * `mine`: the keys, without what would be needed to use them.
/// * `revoke`: deletes one.
#[derive(Clone, Copy, Debug)]
pub struct ApiKeys;
impl Extension for ApiKeys {
    fn name(&self) -> Atom {
        atom!("Ash.Auth.ApiKeys")
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddParts]
    }
    fn describe_action(&self, _: Resource, action: &Action) -> ActionDescription {
        let feature = |title| Feature::new(Place::Run, FeatureKind::Identity, title);
        let feature = match action.name.as_str() {
            "issue" => feature(Said::new(
                "로그인한 사용자의 API 키 발급",
                "ログイン中のユーザーの API キーを発行",
                "Issues an API key for the signed-in user",
                "為登入的使用者核發 API 金鑰",
                "为已登录用户签发 API 密钥",
            ))
            .note(Said::new(
                "키는 이때 한 번만 표시됩니다. 저장되는 것은 SHA-256 해시뿐입니다",
                "キーが表示されるのはこの一度だけです。保存されるのは SHA-256 ハッシュだけです",
                "The key is only shown this once. Only its SHA-256 hash is stored",
                "金鑰只會顯示這一次，系統僅儲存 SHA-256 雜湊值",
                "密钥只显示这一次，系统仅保存 SHA-256 哈希值",
            ))
            .refuses(401, "unauthenticated", "sign in first"),
            "mine" | "revoke" => Feature::new(
                Place::Logic,
                FeatureKind::Identity,
                Said::new(
                    "자신의 키만 다룰 수 있음",
                    "自分のキーだけが対象",
                    "Only for one's own keys",
                    "僅限自己的金鑰",
                    "仅限自己的密钥",
                ),
            ),
            _ => return ActionDescription::default(),
        };
        ActionDescription::default().feature(feature)
    }
}
struct AddParts;
impl Transformer for AddParts {
    fn early(&self) -> bool {
        true
    }
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        ApiKeyParts::extend(dsl);
        // It is on purpose that `mine` is all that others can read.
        dsl.primary_read_warning = false;
        if dsl.labels.is_empty() {
            dsl.labels = labels("API 키", "API キー", "API key", "API 金鑰", "API 密钥");
        }
        Ok(())
    }
}

resource_fragment! {
    pub(crate) ApiKeyParts;

    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false, constraints: [max_length: 100],
            labels: [ko: "이름", ja: "名前", en: "Name", zh_TW: "名稱", zh_CN: "名称"]
        attribute :prefix, :string, public?: true, allow_nil?: false,
            labels: [ko: "키 앞부분", ja: "キーの先頭", en: "Beginning of the key", zh_TW: "金鑰開頭", zh_CN: "密钥开头"]
        attribute :key_hash, :string, allow_nil?: false, sensitive?: true,
            labels: [ko: "키 해시", ja: "キーのハッシュ", en: "Hash of the key", zh_TW: "金鑰雜湊值", zh_CN: "密钥哈希值"]
        attribute :user_type, :string, allow_nil?: false,
            labels: [ko: "사용자 종류", ja: "ユーザーの種類", en: "Kind of user", zh_TW: "使用者類型", zh_CN: "用户类型"]
        attribute :user_key, :string, allow_nil?: false,
            labels: [ko: "사용자 키", ja: "ユーザーのキー", en: "User key", zh_TW: "使用者鍵值", zh_CN: "用户键值"]
        attribute :expires_at, :utc_datetime, public?: true,
            labels: [ko: "만료 일시", ja: "有効期限", en: "Expires at", zh_TW: "到期時間", zh_CN: "到期时间"]
        attribute :last_used_at, :utc_datetime, public?: true,
            labels: [ko: "마지막 사용 일시", ja: "最終使用日時", en: "Last used at", zh_TW: "上次使用時間", zh_CN: "上次使用时间"]
        create_timestamp :inserted_at, public?: true
    }
    identities { identity :key, [:key_hash], pre_check?: true }
    actions {
        read :mine {
            primary? true
            labels [ko: "내 API 키 조회", ja: "自分の API キーを表示", en: "Read my API keys", zh_TW: "查詢我的 API 金鑰",
                zh_CN: "查询我的 API 密钥"]
            prepare |query, context| match Owner::of_actor(&context.actor()) {
                Some(owner) => query.filter(of_owner(&owner)),
                None => query.filter(expr!(false)),
            }
        }
        action :issue, :map {
            labels [ko: "API 키 발급", ja: "API キーを発行", en: "Issue an API key", zh_TW: "核發 API 金鑰", zh_CN: "签发 API 密钥"]
            argument :name, :string, allow_nil?: false, constraints: [max_length: 100],
                labels: [ko: "이름", ja: "名前", en: "Name", zh_TW: "名稱", zh_CN: "名称"]
            argument :expires_at, :utc_datetime,
                labels: [ko: "만료 일시", ja: "有効期限", en: "Expires at", zh_TW: "到期時間", zh_CN: "到期时间"]
            constraints [fields: [
                id: [type: :uuid, allow_nil?: false],
                key: [type: :string, allow_nil?: false,
                    labels: [ko: "API 키", ja: "API キー", en: "API key", zh_TW: "API 金鑰", zh_CN: "API 密钥"]],
                name: [type: :string, allow_nil?: false,
                    labels: [ko: "이름", ja: "名前", en: "Name", zh_TW: "名稱", zh_CN: "名称"]],
                expires_at: [type: :utc_datetime,
                    labels: [ko: "만료 일시", ja: "有効期限", en: "Expires at", zh_TW: "到期時間", zh_CN: "到期时间"]]
            ]]
            run issue
        }
        destroy :revoke {
            primary? true
            require_atomic? false
            labels [ko: "API 키 폐기", ja: "API キーを無効化", en: "Revoke an API key", zh_TW: "撤銷 API 金鑰", zh_CN: "吊销 API 密钥"]
            change |changeset, context| match Owner::of_actor(&context.actor()) {
                Some(owner) => changeset.filter(of_owner(&owner)),
                None => changeset.add_error(AshError::new(ErrorKind::ActionRequiresActor)),
            }
        }
        read :all {
            public? false
            labels [ko: "모든 API 키 조회", ja: "すべての API キーを表示", en: "Read all API keys", zh_TW: "查詢所有 API 金鑰",
                zh_CN: "查询所有 API 密钥"]
        }
        create :add {
            public? false
            labels [ko: "API 키 해시 저장", ja: "API キーのハッシュを保存", en: "Store the hash of an API key",
                zh_TW: "儲存 API 金鑰雜湊值", zh_CN: "保存 API 密钥哈希值"]
            accept [:name, :prefix, :key_hash, :user_type, :user_key, :expires_at]
        }
        update :touch {
            public? false
            require_atomic? false
            labels [ko: "마지막 사용 일시 기록", ja: "最終使用日時を記録", en: "Note when a key was used", zh_TW: "記錄上次使用時間",
                zh_CN: "记录上次使用时间"]
            accept [:last_used_at]
        }
        destroy :remove {
            public? false
            labels [ko: "사용자의 API 키 모두 폐기", ja: "ユーザーの API キーをすべて無効化", en: "Revoke the API keys of a user",
                zh_TW: "撤銷使用者的所有 API 金鑰", zh_CN: "吊销用户的所有 API 密钥"]
        }
    }
}
fn of_owner(owner: &Owner) -> Expr {
    let (kind, key) = (owner.resource.as_str(), owner.key.as_str());
    expr!(user_type == ^kind and user_key == ^key)
}

/// Who has got hold of a key should not be able to make another one that lasts longer.
fn issue(input: &ActionInput, context: &Context) -> Result<Value> {
    let actor = context.actor();
    let owner = Owner::of_actor(&actor)
        .ok_or_else(|| AshError::new(ErrorKind::ActionRequiresActor).resource(input.resource))?;
    if shared(&input.context, "api_key_id").is_some() {
        let error = AshError::unknown("an API key can not be used to issue another one");
        return Err(error.with_class(ErrorClass::Forbidden));
    }
    let key = format!("{PREFIX}{}", token::random());
    let attributes = map! {
        name: input.get_argument("name"),
        expires_at: input.get_argument("expires_at"),
        prefix: &key[..PREFIX.len() + 6],
        key_hash: token::hash(&key),
        user_type: owner.resource,
        user_key: owner.key,
    };
    let changeset = Changeset::for_create(input.resource, "add", attributes, as_system());
    let added = ash::create(changeset, as_system())?;
    let (id, name) = (added.value("id"), added.value("name"));
    Ok(map! { id: id, key: key, name: name, expires_at: added.value("expires_at") }.into())
}

/// Whose key it is, and its id.
pub(crate) fn find(users: Resource, key: &str) -> Result<Option<(Owner, String)>> {
    let Some(resource) = companion(users, &ApiKeys) else { return Ok(None) };
    let query = Query::new(resource).filter(kw! { key_hash: token::hash(key) });
    let Some(found) = ash::read_one(query, as_system().action("all"))? else { return Ok(None) };
    let now = UtcDateTime::now();
    if matches!(found.value("expires_at"), Value::DateTime(expires) if expires <= now) {
        return Ok(None);
    }
    let id = found.value("id").to_string();
    // At most once a minute, so that not every request writes something.
    let minute = Duration::from_secs(60);
    if ash_store::get().put_new(&format!("auth:key-used:{id}"), b"", minute)? {
        let input = map! { last_used_at: now };
        ash::update(Changeset::for_update(&found, "touch", input, as_system()), as_system())?;
    }
    let text = |name: &str| found.value(name).to_string();
    Ok(Some((Owner { resource: text("user_type"), key: text("user_key") }, id)))
}
pub(crate) fn remove_all(user: &Record) -> Result<()> {
    let Some(resource) = companion(user.resource, &ApiKeys) else { return Ok(()) };
    let query = Query::new(resource).filter(of_owner(&Owner::of(user)));
    for key in ash::unpaginated_read(query, as_system().action("all"))? {
        ash::destroy(Changeset::for_destroy(&key, "remove", (), as_system()), as_system())?;
    }
    Ok(())
}
