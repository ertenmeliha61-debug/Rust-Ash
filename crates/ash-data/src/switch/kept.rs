//! The resource of the switches.

use ash::prelude::*;

resource_fragment! {
    pub Fields;
    resource {
        description "Features that are only there for some"
        labels [ko: "기능 스위치", ja: "機能スイッチ", en: "Switch", zh_TW: "功能開關", zh_CN: "功能开关"]
    }
    attributes {
        attribute :name, :string, primary_key?: true, allow_nil?: false, public?: true,
            labels: [ko: "이름", ja: "名前", en: "Name", zh_TW: "名稱", zh_CN: "名称"]
        attribute :percent, :integer, allow_nil?: false, public?: true, default: 0,
            constraints: [min: 0, max: 100],
            labels: [ko: "적용 비율(%)", ja: "適用率（%）", en: "Percent", zh_TW: "套用比例（%）", zh_CN: "启用比例（%）"]
        attribute :actors, {:array, :string}, allow_nil?: false, public?: true, default: [],
            labels: [ko: "대상 사용자", ja: "対象ユーザー", en: "Users", zh_TW: "指定使用者", zh_CN: "指定用户"]
        update_timestamp :updated_at, public?: true
    }
    actions {
        read :read {
            primary? true
            labels [ko: "스위치 조회", ja: "スイッチを表示", en: "Read switches", zh_TW: "查詢功能開關",
                zh_CN: "查询功能开关"]
        }
        create :set {
            labels [ko: "스위치 설정", ja: "スイッチを設定", en: "Set a switch", zh_TW: "設定功能開關",
                zh_CN: "设置功能开关"]
            accept [:name, :percent, :actors]
            upsert? true
            upsert_fields [:percent, :actors, :updated_at]
        }
        destroy :remove {
            primary? true
            labels [ko: "스위치 삭제", ja: "スイッチを削除", en: "Remove a switch", zh_TW: "刪除功能開關",
                zh_CN: "删除功能开关"]
        }
    }
}

resource! {
    /// A switch in the memory of the process.
    pub MemorySwitch, domain: InMemory, data_layer: Ets, fragments: [Fields];
}
domain! {
    /// The domain of [`MemorySwitch`].
    pub InMemory;
    domain { labels [ko: "기능 스위치", ja: "機能スイッチ", en: "Switches", zh_TW: "功能開關", zh_CN: "功能开关"] }
    resources { resource MemorySwitch }
}

#[cfg(feature = "postgres")]
pub use database::{Switch, Switches, TABLE};
#[cfg(feature = "postgres")]
mod database {
    use super::Fields;
    use ash::prelude::*;
    use ash_postgres::Postgres;

    resource! {
        /// A switch in PostgreSQL.
        pub Switch, domain: Switches, data_layer: Postgres, fragments: [Fields];
        postgres { table "ash_switches" }
    }
    domain! {
        /// Add it to the domains of the application, so that `cargo ash codegen` makes the table.
        pub Switches;
        domain { labels [ko: "기능 스위치", ja: "機能スイッチ", en: "Switches", zh_TW: "功能開關", zh_CN: "功能开关"] }
        resources { resource Switch }
    }

    /// The table, for those who write their own migrations.
    pub const TABLE: &str = r#"CREATE TABLE "ash_switches" (
  "name" text NOT NULL,
  "percent" bigint NOT NULL,
  "actors" text[] NOT NULL,
  "updated_at" timestamp NOT NULL,
  CONSTRAINT "ash_switches_pkey" PRIMARY KEY ("name")
);
"#;
}
