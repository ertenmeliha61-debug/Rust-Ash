//! Files that belong to records, on disk or in S3.
//!
//! ```
//! use ash::prelude::*;
//! use ash::types::file::File;
//! use ash_files::{Attachment, Files, Memory, store_file};
//!
//! resource! {
//!     pub Product, domain: Shop, data_layer: Ets, extensions: [Files];
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :name, :string, public?: true
//!         attribute :photo, Attachment, public?: true
//!     }
//!     actions {
//!         defaults [:read, :destroy]
//!         create :add {
//!             accept [:name]
//!             argument :photo, :file
//!             change store_file(:photo, max_size: 5_000_000, types: ["image/png", "image/jpeg"])
//!         }
//!     }
//! }
//! domain! { pub Shop; resources { resource Product { define :add, action: :add, type: :create } } }
//!
//! # fn main() -> ash::Result<()> {
//! // Or `Disk::new("uploads")`, or `S3::new(..)`.
//! ash_files::set_storage(Memory::new());
//!
//! let picture = File::from_bytes(*b"\x89PNG\r\n\x1a\n..");
//! let product = Shop::add(map! { name: "Tea", photo: picture }, ())?;
//! let photo = Attachment::of(&product["photo"]).unwrap();
//! assert_eq!(photo.content_type, "image/png");
//!
//! let text = File::from_bytes(*b"I am a picture");
//! let error = Shop::add(map! { name: "Milk", photo: text }, ()).unwrap_err();
//! assert!(error.to_string().contains("has to be png or jpeg"));
//! # Ok(())
//! # }
//! ```
//!
//! * [`Storage`] is where files are: [`Disk`], [`S3`], [`Memory`] for tests, or one of your own.
//! * [`Attachment`] is the type of an attribute for a file, and [`Files`] the extension that looks after it.
//! * [`store_file`] is the change that takes the file of an argument.
//! * [`FileApi`] has the routes for uploads and downloads.
//!
//! The guide is `docs/files.md`.

mod attachment;
mod change;
mod disk;
mod extension;
mod kind;
mod memory;
mod multipart;
mod routes;
mod s3;
mod send;
mod storage;
mod temporary;
mod ticket;
mod token;
mod words;

pub use attachment::{Attachment, set_address};
pub use change::{StoreFile, store_file};
pub use disk::Disk;
pub use extension::Files;
pub use memory::Memory;
pub use routes::FileApi;
pub use s3::S3;
pub use storage::{About, Info, Link, Part, Storage, UploadLink, check_key, set_storage, storage};
pub use token::set_secret;

/// Compiles the examples of the guide.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/files.md")]
struct Guide;
