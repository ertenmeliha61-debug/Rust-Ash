//! What owners have given to others: one record for each person.

use ash::prelude::*;

resource_fragment! {
    pub Fields;
    resource {
        description "Which sections of the admin pages somebody has"
        labels [ko: "관리자 페이지 권한", ja: "管理画面の権限", en: "Admin permission", zh_TW: "管理後台權限", zh_CN: "管理后台权限"]
    }
    attributes {
        attribute :person_resource, :string, primary_key?: true, allow_nil?: false, public?: true,
            labels: [ko: "계정 종류", ja: "アカウントの種類", en: "Kind of account", zh_TW: "帳號類型", zh_CN: "账号类型"]
        attribute :person_key, :string, primary_key?: true, allow_nil?: false, public?: true,
            labels: [ko: "계정 ID", ja: "アカウント ID", en: "Account ID", zh_TW: "帳號 ID", zh_CN: "账号 ID"]
        attribute :sections, {:array, :string}, allow_nil?: false, public?: true,
            labels: [ko: "사용할 수 있는 메뉴", ja: "使えるメニュー", en: "Sections", zh_TW: "可使用的功能", zh_CN: "可使用的功能"]
        attribute :given_by_resource, :string, public?: true,
            labels: [ko: "권한을 준 계정 종류", ja: "付与者の種類", en: "Kind of giver", zh_TW: "授權者類型", zh_CN: "授权者类型"]
        attribute :given_by_key, :string, public?: true,
            labels: [ko: "권한을 준 계정 ID", ja: "付与者の ID", en: "Giver's ID", zh_TW: "授權者 ID", zh_CN: "授权者 ID"]
        attribute :given_by_name, :string, public?: true,
            labels: [ko: "권한을 준 사람", ja: "付与した人", en: "Given by", zh_TW: "授權者", zh_CN: "授权者"]
        attribute :given_at, :utc_datetime_usec, allow_nil?: false, public?: true,
            labels: [ko: "권한을 준 일시", ja: "付与日時", en: "Given at", zh_TW: "授權時間", zh_CN: "授权时间"]
    }
    actions {
        read :read {
            primary? true
            labels [ko: "권한 조회", ja: "権限を表示", en: "Read permissions", zh_TW: "查詢權限", zh_CN: "查询权限"]
        }
        create :give {
            primary? true
            labels [ko: "권한 부여", ja: "権限を付与", en: "Give a permission", zh_TW: "授予權限", zh_CN: "授予权限"]
            accept [:person_resource, :person_key, :sections, :given_by_resource, :given_by_key, :given_by_name,
                :given_at]
            upsert? true
            upsert_fields [:sections, :given_by_resource, :given_by_key, :given_by_name, :given_at]
        }
        destroy :take_back {
            primary? true
            labels [ko: "기본값으로 되돌리기", ja: "既定に戻す", en: "Back to the default", zh_TW: "恢復預設", zh_CN: "恢复默认"]
        }
    }
}

resource! {
    /// What somebody was given, in the memory of the process. It is gone when the process ends.
    pub MemoryPermission, domain: InMemory, data_layer: Ets, fragments: [Fields];
}
domain! {
    /// The domain of [`MemoryPermission`].
    pub InMemory;
    domain { labels [ko: "관리자 페이지 권한", ja: "管理画面の権限", en: "Admin permissions", zh_TW: "管理後台權限", zh_CN: "管理后台权限"] }
    resources { resource MemoryPermission }
}

#[cfg(feature = "postgres")]
pub use database::{Permission, Permissions, TABLE};
#[cfg(feature = "postgres")]
mod database {
    use super::Fields;
    use ash::prelude::*;
    use ash_postgres::Postgres;

    resource! {
        /// Which sections of the admin pages somebody has, in PostgreSQL.
        pub Permission, domain: Permissions, data_layer: Postgres, fragments: [Fields];
        postgres { table "ash_admin_permissions" }
    }
    domain! {
        /// Add it to the domains of the application, so that `cargo ash codegen` makes the table.
        pub Permissions;
        domain { labels [ko: "관리자 페이지 권한", ja: "管理画面の権限", en: "Admin permissions", zh_TW: "管理後台權限", zh_CN: "管理后台权限"] }
        resources { resource Permission }
    }

    /// The table, for those who write their own migrations.
    pub const TABLE: &str = r#"CREATE TABLE "ash_admin_permissions" (
  "person_resource" text NOT NULL,
  "person_key" text NOT NULL,
  "sections" text[] NOT NULL,
  "given_by_resource" text,
  "given_by_key" text,
  "given_by_name" text,
  "given_at" timestamp NOT NULL,
  CONSTRAINT "ash_admin_permissions_pkey" PRIMARY KEY ("person_resource", "person_key")
);
"#;
}
