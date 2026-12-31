//! What can be bought, and what others think of it.

use super::sales::{Customer, OrderItem};
use ash::FromValue;
use ash::prelude::*;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::validation::Validation;
use ash::types::Atomic;
use ash_api::Expose;
use ash_cache::Cached;
use ash_data::{Archive, History};
use ash_files::{Attachment, Files, store_file};
use ash_jobs::Jobs;
use ash_limits::Limited;

/// `bk 001` and `BK-001` are the same product.
pub struct NormalizeSku;
impl Change for NormalizeSku {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let sku = changeset.get_attribute("sku");
        match sku.as_text() {
            Some(sku) => {
                let sku = sku.trim().to_uppercase().replace(' ', "-");
                changeset.force_change_attribute("sku", sku)
            }
            None => changeset,
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
}

/// Only those who have bought a product know what they are talking about.
pub struct HasBoughtIt;
impl Validation for HasBoughtIt {
    fn validate(&self, subject: SubjectRef<'_>, context: &Context) -> Result<()> {
        let (product, customer) =
            (subject.get_attribute("product_id"), context.actor().field("id"));
        let bought = OrderItem::query().filter(expr!(
            product_id == ^product and order.customer_id == ^customer and order.status != :cancelled
        ));
        match ash::exists(bought, opts! { authorize: false })? {
            true => Ok(()),
            false => Err(AshError::invalid_attribute("product_id", "was not bought by you")),
        }
    }
}

domain! {
    pub Catalog, authorizers: [PolicyAuthorizer];
    domain {
        description "What can be bought, and what others think of it"
        labels [ko: "상품 카탈로그", ja: "商品カタログ", en: "Catalog", zh_TW: "商品目錄", zh_CN: "商品目录"]
    }
    policies {
        bypass actor_attribute_equals(:role, :staff) {
            description "Staff may do everything"
            authorize_if always()
        }
    }
    resources {
        resource Category { define :add_category, action: :create, args: [:name] }
        resource Product {
            define :add_product, action: :add, args: [:name], type: :create
            define :search_products, action: :search, args: [:text], type: :read
            define :put_back, action: :put_back, type: :update
            define :restock_product, action: :restock, type: :update
        }
        resource Review
    }
}

resource! {
    /// A shelf of the shop.
    pub Category, domain: Catalog, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose];
    resource { labels [ko: "상품 분류", ja: "商品カテゴリー", en: "Category", zh_TW: "商品分類", zh_CN: "商品分类"] }
    ets { transaction_group :shop }
    api { actions [:read, :create]  name "categories" }

    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false, constraints: [min_length: 2],
            labels: [ko: "분류 이름", ja: "カテゴリー名", en: "Category name", zh_TW: "分類名稱", zh_CN: "分类名称"]
    }
    relationships { has_many :products, Product, public?: true,
        labels: [ko: "상품 목록", ja: "商品一覧", en: "Products", zh_TW: "商品清單", zh_CN: "商品列表"] }
    aggregates { count :product_count, :products, public?: true,
        labels: [ko: "상품 수", ja: "商品数", en: "Number of products", zh_TW: "商品數量", zh_CN: "商品数量"] }
    identities { identity :unique_name, [:name], eager_check?: true, message: "is there already" }
    actions { defaults [:read, create: [:name]] }
    policies { policy action_type(:read) { authorize_if always() } }
}

resource! {
    /// Something to buy.
    pub Product, domain: Catalog, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose, Cached, Limited, History, Files];
    resource { labels [ko: "상품", ja: "商品", en: "Product", zh_TW: "商品", zh_CN: "商品"] }
    ets { transaction_group :shop }
    api { actions [:read, :search, :add, :reprice, :restock, :change_photo, :discontinue]  name "products" }
    history { ignore [:updated_at] }
    // `Ets` always reads all fields, and `cost` is `sensitive?`. With a database, do not select it instead of allowing it.
    cache { action :search, ttl: 300, sensitive?: true }
    limits { limit :search, to: 100, per: 60, by: :client_ip }

    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false, constraints: [min_length: 3],
            labels: [ko: "상품 이름", ja: "商品名", en: "Product name", zh_TW: "商品名稱", zh_CN: "商品名称"]
        attribute :sku, :string, public?: true, allow_nil?: false,
            labels: [ko: "상품 코드", ja: "商品コード", en: "SKU", zh_TW: "商品編號", zh_CN: "商品编号"]
        attribute :price, :decimal, public?: true, allow_nil?: false, constraints: [min: 0],
            labels: [ko: "판매 가격", ja: "販売価格", en: "Price", zh_TW: "售價", zh_CN: "售价"]
        attribute :stock, :integer, public?: true, allow_nil?: false, default: 0, constraints: [min: 0],
            labels: [ko: "재고 수량", ja: "在庫数", en: "Stock", zh_TW: "庫存數量", zh_CN: "库存数量"]
        /// What the shop has paid. Customers never see it.
        attribute :cost, :decimal, sensitive?: true,
            labels: [ko: "매입 가격", ja: "仕入価格", en: "Purchase price", zh_TW: "進貨價", zh_CN: "进货价"]
        attribute :photo, Attachment, public?: true,
            labels: [ko: "상품 사진", ja: "商品写真", en: "Photo", zh_TW: "商品照片", zh_CN: "商品照片"]
        attribute :discontinued_at, :utc_datetime_usec, public?: true,
            labels: [ko: "판매 종료 일시", ja: "販売終了日時", en: "Discontinued at", zh_TW: "停售時間", zh_CN: "停售时间"]
        update_timestamp :updated_at
    }
    relationships {
        belongs_to :category, Category, public?: true, attribute_public?: true,
            labels: [ko: "상품 분류", ja: "商品カテゴリー", en: "Category", zh_TW: "商品分類", zh_CN: "商品分类"]
        has_many :reviews, Review, public?: true,
            labels: [ko: "상품 후기", ja: "レビュー", en: "Reviews", zh_TW: "商品評價", zh_CN: "商品评价"]
    }
    calculations {
        calculate :available, :boolean, expr(stock > 0 and is_nil(discontinued_at)), public?: true,
            labels: [ko: "구매 가능 여부", ja: "購入可能", en: "Available", zh_TW: "是否可購買", zh_CN: "是否可购买"]
    }
    aggregates {
        avg :average_rating, :reviews, :rating, public?: true,
            labels: [ko: "평균 별점", ja: "平均評価", en: "Average rating", zh_TW: "平均評分", zh_CN: "平均评分"]
        count :review_count, :reviews, public?: true,
            labels: [ko: "후기 수", ja: "レビュー数", en: "Number of reviews", zh_TW: "評價數量", zh_CN: "评价数量"]
    }
    identities { identity :unique_sku, [:sku], eager_check?: true, message: "is used by another product" }

    preparations { prepare build(sort: [name: :asc]) }
    validations {
        validate match(:sku, r"^[A-Z]{2}-\d{3}$") {
            where [changing(:sku)]
            message "has to look like BK-001"
        }
    }

    actions {
        read :read { primary? true  pagination keyset?: true, countable: true, required?: false }
        read :search {
            labels [ko: "상품 검색", ja: "商品を検索", en: "Search products", zh_TW: "搜尋商品", zh_CN: "搜索商品"]
            description "Finds products by a part of their name, and by price."
            argument :text, :string, allow_nil?: false, constraints: [min_length: 2],
                labels: [ko: "검색어", ja: "検索語", en: "Search text", zh_TW: "搜尋文字", zh_CN: "搜索文字"]
            argument :max_price, :decimal, constraints: [min: 0],
                labels: [ko: "최고 가격", ja: "上限価格", en: "Highest price", zh_TW: "最高價格", zh_CN: "最高价格"]
            argument :only_available, :boolean, default: true,
                labels: [ko: "구매 가능한 상품만", ja: "購入可能な商品のみ", en: "Only available products", zh_TW: "只看可購買的商品", zh_CN: "只看可购买的商品"]
            filter expr(contains(string_downcase(name), string_downcase(^arg(:text))))
            filter expr(is_nil(^arg(:max_price)) or price <= ^arg(:max_price))
            filter expr(not ^arg(:only_available) or available)
            prepare build(load: [:average_rating])
            pagination offset?: true, default_limit: 20, countable: true, required?: false
        }
        create :add {
            labels [ko: "상품 등록", ja: "商品を登録", en: "Add product", zh_TW: "新增商品", zh_CN: "新增商品"]
            description "Puts a new product on the shelf."
            accept [:name, :sku, :price, :stock, :cost, :category_id]
            change NormalizeSku
            validate compare(:price, greater_than_or_equal_to: :cost) {
                where [present(:cost)]
                message "is less than what we pay"
            }
        }
        update :reprice {
            labels [ko: "가격 변경", ja: "価格を変更", en: "Change price", zh_TW: "變更售價", zh_CN: "修改售价"]
            accept [:price]
            validate attributes_absent(:discontinued_at) { message "is not sold any more" }
        }
        update :restock {
            labels [ko: "재고 입고", ja: "在庫を補充", en: "Restock", zh_TW: "補貨入庫", zh_CN: "补货入库"]
            description "Counts what has just arrived."
            accept []
            argument :quantity, :integer, allow_nil?: false, constraints: [min: 1, max: 1000],
                labels: [ko: "입고 수량", ja: "入荷数", en: "Quantity that arrived", zh_TW: "進貨數量", zh_CN: "进货数量"]
            change atomic_update(:stock, expr(stock + ^arg(:quantity)))
        }
        update :change_photo {
            labels [ko: "사진 변경", ja: "写真を変更", en: "Change photo", zh_TW: "更換照片", zh_CN: "更换照片"]
            accept []
            require_atomic? false
            argument :photo, :file, allow_nil?: false,
                labels: [ko: "새 사진", ja: "新しい写真", en: "New photo", zh_TW: "新照片", zh_CN: "新照片"]
            change store_file(:photo, max_size: 5_000_000, types: ["image/png", "image/jpeg", "image/webp"])
        }
        destroy :discontinue {
            labels [ko: "판매 종료", ja: "販売を終了", en: "Discontinue", zh_TW: "停售商品", zh_CN: "停售商品"]
            description "Takes it off the shelf. Old orders still know it."
            soft? true
            change set_attribute(:discontinued_at, Value::now)
        }
        update :take {
            labels [ko: "재고 차감", ja: "在庫を引き当て", en: "Reserve stock", zh_TW: "扣除庫存", zh_CN: "扣减库存"]
            description "Reserves some of it for an order."
            public? false
            accept []
            argument :quantity, :integer, allow_nil?: false, constraints: [min: 1],
                labels: [ko: "예약 수량", ja: "引当数", en: "Quantity to reserve", zh_TW: "保留數量", zh_CN: "预留数量"]
            validate expr(stock < ^arg(:quantity) or not is_nil(discontinued_at)) {
                error_expr expr(error(InvalidAttribute, %{field: :stock, message: "is not enough"}))
            }
            change atomic_update(:stock, expr(stock - ^arg(:quantity)))
        }
        update :put_back {
            labels [ko: "재고 복원", ja: "在庫を戻す", en: "Return to stock", zh_TW: "退回庫存", zh_CN: "退回库存"]
            description "Somebody does not want it any more."
            public? false
            accept []
            argument :quantity, :integer, allow_nil?: false, constraints: [min: 1],
                labels: [ko: "되돌릴 수량", ja: "戻す数", en: "Quantity to put back", zh_TW: "歸還數量", zh_CN: "归还数量"]
            change atomic_update(:stock, expr(stock + ^arg(:quantity)))
        }
        update :undo_take {
            labels [ko: "재고 차감 취소", ja: "在庫の引き当てを取り消し", en: "Undo reserving stock", zh_TW: "取消扣除庫存", zh_CN: "取消扣减库存"]
            description "The rest of the order was not possible."
            public? false
            accept []
            require_atomic? false
            argument :changeset, :term, allow_nil?: false
            change |changeset, _| match Changeset::from_value(changeset.get_argument("changeset")) {
                Ok(take) => {
                    let quantity = take.get_argument("quantity");
                    changeset.atomic_update("stock", expr!(stock + ^quantity))
                }
                Err(error) => changeset.add_error(error),
            }
        }
    }
    policies {
        policy action_type(:read) { authorize_if always() }
        policy action([:take, :undo_take]) { authorize_if actor_present() }
    }
}

resource! {
    /// What a customer thinks of a product.
    // The search shows the average rating, so a new review ends what the cache has of it.
    pub Review, domain: Catalog, data_layer: Ets, authorizers: [PolicyAuthorizer], extensions: [Expose, Cached, Archive, Jobs];
    resource { labels [ko: "상품 후기", ja: "商品レビュー", en: "Review", zh_TW: "商品評價", zh_CN: "商品评价"] }
    ets { transaction_group :shop }
    api { actions [:read, :write, :delete, :read_archived, :restore]  name "reviews" }
    // Staff can bring back what somebody has deleted by mistake.
    archive { keep_days 30 }
    jobs { schedule :purge_expired, cron: "0 4 * * *", timezone: "Asia/Seoul" }

    attributes {
        uuid_primary_key :id
        attribute :rating, :integer, public?: true, allow_nil?: false, constraints: [min: 1, max: 5],
            labels: [ko: "별점", ja: "評価", en: "Rating", zh_TW: "評分", zh_CN: "评分"]
        attribute :text, :string, public?: true, constraints: [max_length: 2000],
            labels: [ko: "후기 내용", ja: "レビュー本文", en: "Review text", zh_TW: "評價內容", zh_CN: "评价内容"]
        create_timestamp :written_at {
            public? true
            labels [ko: "작성 일시", ja: "投稿日時", en: "Written at", zh_TW: "撰寫時間", zh_CN: "撰写时间"]
        }
    }
    relationships {
        belongs_to :product, Product, public?: true, attribute_public?: true, allow_nil?: false,
            labels: [ko: "후기 상품", ja: "対象商品", en: "Product", zh_TW: "評價商品", zh_CN: "评价商品"]
        belongs_to :author, Customer, public?: true, allow_nil?: false,
            labels: [ko: "작성자", ja: "投稿者", en: "Author", zh_TW: "作者", zh_CN: "作者"]
    }
    identities { identity :one_per_product, [:product_id, :author_id], message: "has a review of yours" }
    actions {
        defaults [:read]
        create :write {
            labels [ko: "후기 작성", ja: "レビューを書く", en: "Write a review", zh_TW: "撰寫評價", zh_CN: "撰写评价"]
            description "Says what you think of something that you have bought. A second review replaces the first one."
            accept [:product_id, :rating, :text]
            upsert? true
            upsert_identity :one_per_product
            upsert_fields [:rating, :text]
            change relate_actor(:author)
            validate HasBoughtIt { only_when_valid? true }
        }
        destroy :delete { primary? true }
    }
    policies {
        // Not `:read_archived`, which is for staff.
        policy action(:read) { authorize_if always() }
        policy action_type(:create) { authorize_if actor_present() }
        policy action_type(:destroy) {
            description "Authors can take back what they have written"
            authorize_if relates_to_actor_via(:author)
        }
    }
}
