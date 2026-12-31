//! The resource of the versions.

use ash::prelude::*;

resource_fragment! {
    pub Fields;
    resource {
        description "Who changed what, and when"
        labels [ko: "변경 이력", ja: "変更履歴", en: "Version", zh_TW: "變更紀錄", zh_CN: "变更记录"]
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :resource, :string, allow_nil?: false, public?: true,
            labels: [ko: "리소스", ja: "リソース", en: "Resource", zh_TW: "資源", zh_CN: "资源"]
        attribute :key, :string, allow_nil?: false, public?: true,
            labels: [ko: "레코드 ID", ja: "レコード ID", en: "Record ID", zh_TW: "資料 ID", zh_CN: "记录 ID"]
        attribute :action, :string, allow_nil?: false, public?: true,
            labels: [ko: "액션", ja: "アクション", en: "Action", zh_TW: "動作", zh_CN: "操作"]
        attribute :action_type, :string, allow_nil?: false, public?: true,
            labels: [ko: "종류", ja: "種類", en: "Kind", zh_TW: "類型", zh_CN: "类型"]
        attribute :at, :utc_datetime_usec, allow_nil?: false, public?: true,
            labels: [ko: "변경 일시", ja: "変更日時", en: "Changed at", zh_TW: "變更時間", zh_CN: "变更时间"]
        attribute :actor_resource, :string, public?: true,
            labels: [ko: "변경한 주체의 종류", ja: "変更者の種類", en: "Kind of actor", zh_TW: "操作者類型",
                zh_CN: "操作者类型"]
        attribute :actor_key, :string, public?: true,
            labels: [ko: "변경한 사람", ja: "変更者", en: "Changed by", zh_TW: "操作者", zh_CN: "操作者"]
        attribute :tenant, :string, public?: true,
            labels: [ko: "테넌트", ja: "テナント", en: "Tenant", zh_TW: "租戶", zh_CN: "租户"]
        attribute :request_id, :string, public?: true,
            labels: [ko: "요청 ID", ja: "リクエスト ID", en: "Request ID", zh_TW: "請求 ID", zh_CN: "请求 ID"]
        attribute :changes, :map, allow_nil?: false, public?: true,
            labels: [ko: "변경 내용", ja: "変更内容", en: "Changes", zh_TW: "變更內容", zh_CN: "变更内容"]
        attribute :input, :map, public?: true,
            labels: [ko: "입력", ja: "入力", en: "Input", zh_TW: "輸入內容", zh_CN: "输入内容"]
    }
    actions {
        read :read {
            primary? true
            labels [ko: "변경 이력 조회", ja: "変更履歴を表示", en: "Read versions", zh_TW: "查詢變更紀錄",
                zh_CN: "查询变更记录"]
            pagination required?: false, offset?: true, keyset?: true
        }
        create :add {
            labels [ko: "변경 이력 추가", ja: "変更履歴を追加", en: "Add a version", zh_TW: "新增變更紀錄",
                zh_CN: "添加变更记录"]
            accept [:resource, :key, :action, :action_type, :at, :actor_resource, :actor_key, :tenant, :request_id,
                :changes, :input]
        }
        destroy :delete {
            labels [ko: "변경 이력 삭제", ja: "変更履歴を削除", en: "Delete a version", zh_TW: "刪除變更紀錄",
                zh_CN: "删除变更记录"]
        }
    }
}

resource! {
    /// One change of a record, for resources that are not in PostgreSQL. It is gone when the process ends.
    pub MemoryVersion, domain: InMemory, data_layer: Ets, fragments: [Fields];
}
domain! {
    /// The domain of [`MemoryVersion`].
    pub InMemory;
    domain { labels [ko: "변경 이력", ja: "変更履歴", en: "History", zh_TW: "變更紀錄", zh_CN: "变更记录"] }
    resources { resource MemoryVersion }
}

#[cfg(feature = "postgres")]
pub use database::{TABLE, Version, Versions};
#[cfg(feature = "postgres")]
mod database {
    use super::Fields;
    use ash::prelude::*;
    use ash_postgres::Postgres;

    resource! {
        /// One change of a record in PostgreSQL.
        pub Version, domain: Versions, data_layer: Postgres, fragments: [Fields];
        postgres { table "ash_versions" }
        // Its index finds the versions of a record.
        identities { identity :of_record, [:resource, :key, :id] }
    }
    domain! {
        /// Add it to the domains of the application, so that `cargo ash codegen` makes the table.
        pub Versions;
        domain { labels [ko: "변경 이력", ja: "変更履歴", en: "History", zh_TW: "變更紀錄", zh_CN: "变更记录"] }
        resources { resource Version }
    }

    /// The table, for those who write their own migrations.
    pub const TABLE: &str = r#"CREATE TABLE "ash_versions" (
  "id" uuid NOT NULL,
  "resource" text NOT NULL,
  "key" text NOT NULL,
  "action" text NOT NULL,
  "action_type" text NOT NULL,
  "at" timestamp NOT NULL,
  "actor_resource" text,
  "actor_key" text,
  "tenant" text,
  "request_id" text,
  "changes" jsonb NOT NULL,
  "input" jsonb,
  CONSTRAINT "ash_versions_pkey" PRIMARY KEY ("id")
);
CREATE UNIQUE INDEX "ash_versions_of_record_index" ON "ash_versions" ("resource", "key", "id");
"#;
}
