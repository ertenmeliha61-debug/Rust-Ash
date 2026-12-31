//! Which user belongs to an account at another service.

use crate::actions::as_system;
use crate::user::Owner;
use crate::words::labels;
use ash::prelude::*;
use ash::resource::transformers::Transformer;
use ash::resource::{Extension, ResourceDsl};
use ash::{AshError, Atom, Result};

/// Makes a resource of yours the list of accounts at other services that users sign in with. It adds the attributes
/// and actions, and needs nothing but a place to keep them:
///
/// ```
/// use ash::prelude::*;
///
/// resource! { pub Identity, domain: Accounts, data_layer: Ets, extensions: [ash_auth::Identities]; }
/// domain! { pub Accounts; resources { resource Identity } }
/// # fn main() { assert!(Identity::resource().attribute("subject").is_some()); }
/// ```
///
/// It has to be in the domain of the users. Only this crate uses it, so none of its actions can be called by clients.
#[derive(Clone, Copy, Debug)]
pub struct Identities;
impl Extension for Identities {
    fn name(&self) -> Atom {
        atom!("Ash.Auth.Identities")
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddParts]
    }
}
struct AddParts;
impl Transformer for AddParts {
    fn early(&self) -> bool {
        true
    }
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        IdentityParts::extend(dsl);
        if dsl.labels.is_empty() {
            dsl.labels = labels(
                "외부 로그인 계정",
                "外部ログインアカウント",
                "Sign-in account",
                "第三方登入帳號",
                "第三方登录账号",
            );
        }
        Ok(())
    }
}

resource_fragment! {
    pub(crate) IdentityParts;

    attributes {
        uuid_primary_key :id
        attribute :provider, :string, allow_nil?: false,
            labels: [ko: "로그인 서비스", ja: "ログインサービス", en: "Service", zh_TW: "登入服務", zh_CN: "登录服务"]
        attribute :subject, :string, allow_nil?: false, sensitive?: true,
            constraints: [trim?: false, allow_empty?: true],
            labels: [ko: "서비스의 사용자 ID", ja: "サービス側のユーザー ID", en: "User ID at the service",
                zh_TW: "服務的使用者 ID", zh_CN: "服务的用户 ID"]
        attribute :user_type, :string, allow_nil?: false,
            labels: [ko: "사용자 종류", ja: "ユーザーの種類", en: "Kind of user", zh_TW: "使用者類型", zh_CN: "用户类型"]
        attribute :user_key, :string, allow_nil?: false,
            labels: [ko: "사용자 키", ja: "ユーザーのキー", en: "User key", zh_TW: "使用者鍵值", zh_CN: "用户键值"]
        create_timestamp :inserted_at
    }
    identities { identity :account, [:provider, :subject], pre_check?: true }
    actions {
        read :read { primary? true  public? false }
        create :add {
            public? false
            labels [ko: "외부 계정 연결", ja: "外部アカウントを連携", en: "Link an account", zh_TW: "連結第三方帳號",
                zh_CN: "关联第三方账号"]
            accept [:provider, :subject, :user_type, :user_key]
        }
        destroy :remove {
            public? false
            labels [ko: "외부 계정 연결 해제", ja: "外部アカウントの連携を解除", en: "Unlink an account",
                zh_TW: "解除第三方帳號連結", zh_CN: "取消关联第三方账号"]
        }
    }
}

/// The resource with an extension that belongs to a resource of users: the one in the same domain.
pub(crate) fn companion(users: Resource, extension: &dyn Extension) -> Option<Resource> {
    let has_it = |resource: &&Resource| {
        resource.extensions().iter().any(|other| other.name() == extension.name())
    };
    users.domain()?.resources().iter().find(has_it).copied()
}
fn identities(users: Resource) -> Result<Resource> {
    companion(users, &Identities).ok_or_else(|| {
        let message = "to sign in with others, the domain needs a resource with the extension \
                       `ash_auth::Identities`";
        AshError::framework(message)
    })
}

pub(crate) fn find(users: Resource, provider: Atom, subject: &str) -> Result<Option<Owner>> {
    let filter = kw! { provider: provider.as_str(), subject: subject };
    let found = ash::read_one(Query::new(identities(users)?).filter(filter), as_system())?;
    Ok(found.map(|identity| Owner {
        resource: identity.value("user_type").to_string(),
        key: identity.value("user_key").to_string(),
    }))
}
pub(crate) fn add(users: Resource, provider: Atom, subject: &str, user: &Record) -> Result<()> {
    let owner = Owner::of(user);
    let input = map! {
        provider: provider.as_str(), subject: subject, user_type: owner.resource, user_key: owner.key,
    };
    let resource = identities(users)?;
    let changeset = Changeset::for_create(resource, "add", input, as_system());
    ash::create(changeset, as_system()).map(|_| ())
}
