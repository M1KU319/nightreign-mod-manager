//! 存档命名与目录识别。
//!
//! 规则来自需求与 me3 的实现：
//!
//! - 存档目录里同时有原版存档和各个 Mod 存档，文件名即身份。
//! - me3 的 `savefile` 只接受文件名，替代存档与原版存档落在同一个目录。
//! - 伴随文件是 `<存档名>.bak`（由 me3 源码推断：它在完整文件名后追加 `.bak`）。
//! - 原版存档 `NR0000.sl2` 只读，任何生成的名字都不能与它相同。

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ids::PackId;

/// 原版存档的文件名。
pub const VANILLA_SAVE: &str = "NR0000.sl2";

/// 一个存档文件名。
///
/// 格式：`NR` 开头，后接 3 到 19 个大写字母、数字或连字符，以 `.sl2` 结尾。
/// 只用 ASCII，是为了让文件名在 Steam 云、Windows 路径和日志里都不出问题。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SaveName(String);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SaveNameError {
    #[error("存档文件名 {0:?} 不合法：应以 NR 开头、只含大写字母、数字和连字符，并以 .sl2 结尾")]
    Invalid(String),
    #[error("存档序号必须在 1 到 99 之间：{0}")]
    Sequence(u16),
}

impl SaveName {
    pub fn vanilla() -> Self {
        Self(VANILLA_SAVE.to_owned())
    }

    pub fn parse(value: &str) -> Result<Self, SaveNameError> {
        let invalid = || SaveNameError::Invalid(value.to_owned());
        let stem = value.strip_suffix(".sl2").ok_or_else(invalid)?;
        let body = stem.strip_prefix("NR").ok_or_else(invalid)?;
        let well_formed = (3..=19).contains(&body.len())
            && body.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
        if well_formed { Ok(Self(value.to_owned())) } else { Err(invalid()) }
    }

    /// 为某个整合包生成第 `sequence` 个存档名，例如 `NRP3F2A01-01.sl2`。
    ///
    /// 前缀 `NRP` 保证永远不会撞上原版存档 `NR0000.sl2`。
    pub fn generate(pack: &PackId, sequence: u16) -> Result<Self, SaveNameError> {
        if !(1..=99).contains(&sequence) {
            return Err(SaveNameError::Sequence(sequence));
        }
        Ok(Self(format!("NRP{}-{sequence:02}.sl2", pack.fingerprint())))
    }

    pub fn is_vanilla(&self) -> bool {
        self.0 == VANILLA_SAVE
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 游戏为这个存档维护的伴随备份文件名。
    pub fn backup_companion(&self) -> String {
        format!("{}.bak", self.0)
    }
}

impl fmt::Display for SaveName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SaveName {
    type Err = SaveNameError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

impl TryFrom<String> for SaveName {
    type Error = SaveNameError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<SaveName> for String {
    fn from(value: SaveName) -> Self {
        value.0
    }
}

/// 目录里一个文件的事实，由调用方从文件系统读出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveFileFact {
    pub file_name: String,
    pub size_bytes: u64,
    pub modified_unix_ms: i64,
}

/// 一个存档槽位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveSlot {
    pub name: SaveName,
    pub vanilla: bool,
    pub size_bytes: u64,
    pub modified_unix_ms: i64,
    pub has_backup_companion: bool,
}

/// 从目录里的文件名列表识别存档。
///
/// 不是存档的文件（例如图形设置）一律忽略；没有对应主文件的孤立 `.bak` 也忽略。
/// 结果里原版存档排第一，其余按文件名排序。
pub fn scan_saves(facts: &[SaveFileFact]) -> Vec<SaveSlot> {
    let mut slots: Vec<SaveSlot> = facts
        .iter()
        .filter_map(|fact| {
            SaveName::parse(&fact.file_name).ok().map(|name| SaveSlot {
                vanilla: name.is_vanilla(),
                name,
                size_bytes: fact.size_bytes,
                modified_unix_ms: fact.modified_unix_ms,
                has_backup_companion: false,
            })
        })
        .collect();
    for fact in facts {
        let Some(base) = fact.file_name.strip_suffix(".bak") else { continue };
        if let Some(slot) = slots.iter_mut().find(|slot| slot.name.as_str() == base) {
            slot.has_backup_companion = true;
        }
    }
    slots.sort_by(|a, b| b.vanilla.cmp(&a.vanilla).then_with(|| a.name.cmp(&b.name)));
    slots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(name: &str) -> SaveFileFact {
        SaveFileFact { file_name: name.into(), size_bytes: 1024, modified_unix_ms: 1 }
    }

    #[test]
    fn accepts_vanilla_and_generated_names() {
        assert!(SaveName::vanilla().is_vanilla());
        assert!(SaveName::parse(VANILLA_SAVE).expect("原版存档").is_vanilla());
        let pack = PackId::new("my-pack").expect("合法标识");
        let generated = SaveName::generate(&pack, 1).expect("生成");
        assert_eq!(generated.as_str(), "NRP4B238E-01.sl2");
        assert!(!generated.is_vanilla());
        assert_eq!(generated.backup_companion(), "NRP4B238E-01.sl2.bak");
    }

    #[test]
    fn generated_names_are_valid_and_unique_per_sequence() {
        let pack = PackId::new("my-pack").expect("合法标识");
        let first = SaveName::generate(&pack, 1).expect("生成");
        let second = SaveName::generate(&pack, 2).expect("生成");
        assert_ne!(first, second);
        for name in [&first, &second] {
            assert_eq!(SaveName::parse(name.as_str()).expect("可解析"), *name);
        }
        assert_eq!(SaveName::generate(&pack, 0), Err(SaveNameError::Sequence(0)));
        assert_eq!(SaveName::generate(&pack, 100), Err(SaveNameError::Sequence(100)));
    }

    #[test]
    fn rejects_unsafe_file_names() {
        for name in [
            "nr0000.sl2", "NR0000.SL2", "NR0000.sl2.bak", "NR.sl2", "NR0000 .sl2", "NR0000.sl2.exe",
            "NR../x.sl2", "NR0000\\x.sl2", "NR中文.sl2", "x.sl2", "NR0000.sl2\n",
        ] {
            assert!(SaveName::parse(name).is_err(), "{name:?} 应当被拒绝");
        }
    }

    #[test]
    fn scan_merges_companions_and_ignores_other_files() {
        let facts = [
            fact("GraphicsConfig.ini"),
            fact("NRP3F2A01-02.sl2"),
            fact("NR0000.sl2.bak"),
            fact("NRP3F2A01-01.sl2"),
            fact("NRP3F2A01-01.sl2.bak"),
            fact("NRORPHAN.sl2.bak"),
            fact("NR0000.sl2"),
        ];
        let slots = scan_saves(&facts);
        let names: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["NR0000.sl2", "NRP3F2A01-01.sl2", "NRP3F2A01-02.sl2"]);
        assert!(slots[0].vanilla && slots[0].has_backup_companion);
        assert!(slots[1].has_backup_companion);
        assert!(!slots[2].has_backup_companion);
    }
}
