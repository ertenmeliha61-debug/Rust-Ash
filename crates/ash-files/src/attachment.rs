//! What a record knows about its file.

use crate::kind::disposition;
use crate::storage::{Link, storage};
use crate::token::{Purpose, sign};
use ash::error::TypeError;
use ash::resource::calculation::Calculation;
use ash::types::new_type::NewType;
use ash::types::{AsType, StorageType, TypeResult};
use ash::value::StructValue;
use ash::{Atom, CalculationContext, Keyword, LoadStatement, Query, Record, Result, Type, TypeRef};
use ash::{Value, atom, kw};
use parking_lot::RwLock;
use serde_json::json;
use std::sync::LazyLock;
use std::time::Duration;

/// The type of an attribute for a file, and its value.
///
/// ```
/// use ash::prelude::*;
/// use ash_files::{Attachment, Files};
///
/// resource! {
///     pub Product, domain: Shop, data_layer: Ets, extensions: [Files];
///     attributes { uuid_primary_key :id  attribute :photo, Attachment, public?: true }
///     actions { defaults [:read] }
/// }
/// domain! { pub Shop; resources { resource Product } }
///
/// # fn photo(product: &Record) {
/// if let Some(photo) = Attachment::of(&product["photo"]) {
///     println!("{} has {} bytes", photo.filename, photo.size);
/// }
/// # }
/// ```
///
/// Data layers store it as a map, which is `jsonb` in PostgreSQL. The only input that clients can give to such an
/// attribute is `null`: with anything else, they could take the file of somebody else.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    /// The name in the storage. It is no secret, since nobody gets a file with it alone.
    pub key: String,
    /// What the client has called the file, without anything dangerous.
    pub filename: String,
    pub content_type: String,
    pub size: u64,
    /// In hexadecimal digits. `None` for a file that was sent to the storage directly.
    pub sha256: Option<String>,
}
impl Attachment {
    /// The file that is in an attribute. `None` when there is none, or the attribute was not selected.
    pub fn of(value: &Value) -> Option<Attachment> {
        let Value::Struct(value) = value else { return None };
        if value.name != name() {
            return None;
        }
        let text = |field| value.get(field)?.as_str().map(str::to_owned);
        Some(Attachment {
            key: text("key")?,
            filename: text("filename")?,
            content_type: text("content_type")?,
            size: value.get("size")?.as_int()?.try_into().ok()?,
            sha256: text("sha256"),
        })
    }
    /// The value for the attribute.
    pub fn to_value(&self) -> Value {
        let mut value = StructValue::new(name());
        value.fields.insert(atom!("key"), self.key.as_str().into());
        value.fields.insert(atom!("filename"), self.filename.as_str().into());
        value.fields.insert(atom!("content_type"), self.content_type.as_str().into());
        value.fields.insert(atom!("size"), Value::Int(self.size.into()));
        value
            .fields
            .insert(atom!("sha256"), self.sha256.as_deref().map_or(Value::Nil, Value::from));
        value.into()
    }
    /// An address where everybody who knows it can read the file for this time. Check before who may have it.
    pub fn link(&self, time: Duration) -> Result<String> {
        let (content_type, disposition) =
            (self.content_type.clone(), disposition(&self.filename, &self.content_type));
        let link = Link { time, content_type, disposition };
        if let Some(address) = storage()?.link(&self.key, &link)? {
            return Ok(address);
        }
        let about = json!([self.key, link.content_type, link.disposition]);
        Ok(format!("{}/signed/{}", address(), sign(Purpose::Read, about, time)))
    }
}
fn name() -> Atom {
    atom!("Ash.Files.Attachment")
}

static ADDRESS: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new("/files".to_owned()));

/// Where clients find the routes of [`FileApi`](crate::FileApi), such as `https://shop.example/files`. It is `/files`
/// by default. Links to files that are not in S3 begin with it.
pub fn set_address(address: &str) {
    *ADDRESS.write() = address.trim_end_matches('/').to_owned();
}
pub(crate) fn address() -> String {
    ADDRESS.read().clone()
}

pub(crate) struct AttachmentType;
impl AsType for Attachment {
    fn type_ref() -> TypeRef {
        static TYPE: LazyLock<TypeRef> = LazyLock::new(|| {
            let type_ = TypeRef::Module(&AttachmentType);
            ash::types::registry::register(type_.clone());
            type_
        });
        TYPE.clone()
    }
}
pub(crate) fn is_attachment(type_: &TypeRef) -> bool {
    type_.module().is_some_and(|type_| type_.name() == name())
}
impl Type for AttachmentType {
    fn name(&self) -> Atom {
        name()
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(Value::Nil),
            // Nothing that comes from outside of the program is a struct.
            value if Attachment::of(&value).is_some() => Ok(value),
            _ => Err(TypeError::message("can only be set with a file")),
        }
    }
    fn cast_stored(&self, value: Value, _: &Keyword) -> TypeResult {
        let Value::Map(stored) = &value else {
            return match value.is_nil() || Attachment::of(&value).is_some() {
                true => Ok(value),
                false => Err(TypeError::Invalid),
            };
        };
        let text = |name| stored.get_name(name)?.as_str().map(str::to_owned);
        let attachment = || {
            Some(Attachment {
                key: text("key")?,
                filename: text("filename")?,
                content_type: text("content_type")?,
                size: stored.get_name("size")?.as_int()?.try_into().ok()?,
                sha256: text("sha256"),
            })
        };
        attachment().map(|attachment| attachment.to_value()).ok_or(TypeError::Invalid)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        match &value {
            Value::Nil => Ok(value),
            Value::Struct(fields) if fields.name == name() => {
                let fields = fields.fields.iter();
                let map: ash::Map = fields
                    .map(|(name, value)| (Value::from(name.as_str()), value.clone()))
                    .collect();
                Ok(map.into())
            }
            _ => Err(TypeError::Invalid),
        }
    }
    fn matches_type(&self, value: &Value, _: &Keyword) -> bool {
        Attachment::of(value).is_some()
    }
    fn describe(&self, _: &Keyword) -> Option<String> {
        Some("A file that is stored".to_owned())
    }
    /// So that APIs know its fields.
    fn new_type(&self) -> Option<&dyn NewType> {
        Some(self)
    }
}
impl NewType for AttachmentType {
    fn subtype_of(&self) -> TypeRef {
        TypeRef::from("struct")
    }
    fn subtype_constraints(&self) -> Keyword {
        FIELDS.clone()
    }
    fn constraints_of_subtype(&self, _: &Keyword) -> Keyword {
        FIELDS.clone()
    }
}
static FIELDS: LazyLock<Keyword> = LazyLock::new(|| {
    let field = |type_: &str, labels: [&str; 5]| {
        let [ko, ja, en, zh_tw, zh_cn] = labels;
        let labels = kw! { ko: ko, ja: ja, en: en, "zh-TW": zh_tw, "zh-CN": zh_cn };
        kw! { type: TypeRef::from(type_), "allow_nil?": false, labels: labels }
    };
    let filename = ["파일 이름", "ファイル名", "File name", "檔案名稱", "文件名"];
    let content_type = ["파일 형식", "ファイル形式", "File type", "檔案類型", "文件类型"];
    let size =
        ["크기 (바이트)", "サイズ (バイト)", "Size in bytes", "大小（位元組）", "大小（字节）"];
    let key = ["저장소 키", "ストレージのキー", "Key in the storage", "儲存空間鍵值", "存储键"];
    let hash = ["SHA-256"; 5];
    let attachment = name();
    let fields = kw! {
        key: field("string", key),
        filename: field("string", filename),
        content_type: field("string", content_type),
        size: field("integer", size),
        sha256: field("string", hash).with(atom!("allow_nil?"), true),
    };
    kw! { fields: fields, instance_of: attachment }
});

/// How long the links of the calculations work.
pub(crate) const LINK_TIME: Duration = Duration::from_secs(10 * 60);

/// `photo_url` for the attribute `photo`.
pub(crate) struct Address(pub Atom);
impl Calculation for Address {
    fn name(&self) -> Atom {
        atom!("Ash.Files.Address")
    }
    fn opts(&self) -> Keyword {
        kw! { attribute: self.0 }
    }
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        self.0.into()
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let link = |record: &Record| match Attachment::of(&record.value(self.0)) {
            Some(attachment) => attachment.link(LINK_TIME).map(Value::from),
            None => Ok(Value::Nil),
        };
        records.iter().map(link).collect::<Result<_>>().map(Some)
    }
}
