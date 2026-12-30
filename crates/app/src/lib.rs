//! 夜渡宿主：把契约层的请求接到领域规则和平台上。
//!
//! 宿主不依赖任何界面框架。Tauri 壳（`nightferry-shell`）把这里的函数暴露成命令，
//! 再把 [`nightferry_contract::AppEvent`] 发给界面；规则一律来自 `nightferry-domain`，
//! 这里只负责读环境、组装数据、读写文件和转换类型。
#![forbid(unsafe_code)]

mod host;
pub mod library;
mod sample;
mod state;

pub use host::Host;
pub use host::local::{LocalImportJob, PreparedImport};
pub use library::{Library, LibraryError, MemoryLibrary};
pub use sample::{sample_host, SAMPLE_PACK_IDS};
