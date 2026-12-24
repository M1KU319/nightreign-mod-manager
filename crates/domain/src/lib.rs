//! 夜渡的领域规则。
//!
//! 这一层不碰文件系统、不联网、不依赖操作系统，所以每条规则都能在任意机器上直接测试：
//!
//! - [`manifest`]：整合包清单 `pack.toml` 的格式与校验。
//! - [`profile`]：生成给 me3 的 `.me3` 配置，`start_online` 永远是 `false`。
//! - [`save`]：存档命名、原版存档保护、伴随 `.bak` 的识别。
//! - [`share`]：分享码的编码与解码。
//! - [`plan`]：粘贴分享码后的安装计划。
//! - [`verify`]：出发前的一致性校验。
//! - [`library`]：按内容寻址的 Mod 库。
#![forbid(unsafe_code)]

pub mod ids;
pub mod library;
pub mod manifest;
pub mod matches;
pub mod plan;
pub mod profile;
pub mod save;
pub mod share;
pub mod verify;

pub use ids::{PackId, PackIdError};
pub use library::{BlobId, BlobIdError};
pub use manifest::{
    ConfigEntry, GameId, ManifestError, ModEntry, ModKind, ModSource, PackManifest, PackMeta,
    SourceKind, MANIFEST_SCHEMA,
};
pub use plan::{plan_install, InstallMode, PlanAction, PlanItem, PlanSummary};
pub use profile::{Me3Profile, ProfileNative, ProfilePackage, ResolvedMod, START_ONLINE};
pub use save::{scan_saves, SaveFileFact, SaveName, SaveNameError, SaveSlot, VANILLA_SAVE};
pub use share::{decode_share_code, encode_share_code, ShareError, SHARE_PREFIX};
pub use verify::{verify_pack, Issue, Readiness, SaveProblem, Severity, VerifyInput};
