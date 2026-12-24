//! 整合包标识。

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// 整合包标识：同时是整合包文件夹名，也是 me3 里包条目的命名前缀。
///
/// 只允许小写字母、数字、连字符和下划线，以字母或数字开头，长度 2 到 32。
/// 这样它可以直接当文件夹名，也能安全地拼进存档文件名。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PackId(String);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PackIdError {
    #[error("整合包标识不能为空")]
    Empty,
    #[error(
        "整合包标识 {0:?} 不合法：只能用小写字母、数字、连字符和下划线，以字母或数字开头，长度 2 到 32"
    )]
    Invalid(String),
}

impl PackId {
    pub fn new(value: impl Into<String>) -> Result<Self, PackIdError> {
        let value = value.into();
        if value.is_empty() {
            return Err(PackIdError::Empty);
        }
        let mut chars = value.chars();
        let first_ok = chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !(2..=32).contains(&value.len()) || !first_ok || !rest_ok {
            return Err(PackIdError::Invalid(value));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 标识的 6 位十六进制指纹，用来生成存档文件名。
    ///
    /// 同一标识在任何机器上得到同一个指纹；不同标识撞到同一指纹的概率可以忽略，
    /// 而且存档名里还带着序号。
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.0.as_bytes());
        digest.iter().take(3).map(|b| format!("{b:02X}")).collect()
    }
}

impl fmt::Display for PackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for PackId {
    type Err = PackIdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for PackId {
    type Error = PackIdError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<PackId> for String {
    fn from(value: PackId) -> Self {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_slugs() {
        for id in ["my-pack", "pack_2", "ab", "a1"] {
            assert!(PackId::new(id).is_ok(), "{id} 应当合法");
        }
    }

    #[test]
    fn rejects_unsafe_ids() {
        for id in ["", "a", "My-Pack", "my pack", "my.pack", "-pack", "整合包", "x".repeat(33).as_str()] {
            assert!(PackId::new(id).is_err(), "{id:?} 应当被拒绝");
        }
        assert_eq!(PackId::new(""), Err(PackIdError::Empty));
    }

    #[test]
    fn fingerprint_is_stable_and_six_hex_digits() {
        let a = PackId::new("my-pack").expect("合法标识");
        let b = PackId::new("my-pack").expect("合法标识");
        assert_eq!(a.fingerprint(), b.fingerprint());
        assert_eq!(a.fingerprint().len(), 6);
        assert!(a.fingerprint().chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn serde_round_trip_validates() {
        let id = PackId::new("my-pack").expect("合法标识");
        let json = serde_json::to_string(&id).expect("序列化");
        assert_eq!(json, "\"my-pack\"");
        assert_eq!(serde_json::from_str::<PackId>(&json).ok(), Some(id));
        assert!(serde_json::from_str::<PackId>("\"My Pack\"").is_err());
    }
}
