//! 按内容寻址的 Mod 库。
//!
//! 库里的每个对象以内容的 sha256 命名，所以同一个文件无论从哪个整合包、哪次下载进来，
//! 在磁盘上只有一份。

use std::{fmt, path::PathBuf, str::FromStr};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// 一个内容的 sha256，64 位小写十六进制。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BlobId(String);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BlobIdError {
    #[error("sha256 必须是 64 位十六进制字符：{0:?}")]
    Invalid(String),
}

impl BlobId {
    /// 对一段字节求 sha256。
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let digest = Sha256::digest(bytes);
        Self(digest.iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn parse(value: &str) -> Result<Self, BlobIdError> {
        if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self(value.to_ascii_lowercase()))
        } else {
            Err(BlobIdError::Invalid(value.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 库内的相对路径：`sha256/<前两位>/<后两位>/<完整哈希>`。
    ///
    /// 两级目录只是为了不让单个目录里堆上几千个条目。
    pub fn relative_path(&self) -> PathBuf {
        let (head, tail) = self.0.split_at(2);
        let second = &tail[tail.len() - 2..];
        PathBuf::from("sha256").join(head).join(second).join(&self.0)
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for BlobId {
    type Err = BlobIdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

impl TryFrom<String> for BlobId {
    type Error = BlobIdError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<BlobId> for String {
    fn from(value: BlobId) -> Self {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_known_input() {
        // 空串的 sha256 是公开的已知值。
        assert_eq!(
            BlobId::from_bytes(b"").as_str(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn parse_is_case_insensitive_but_normalizes() {
        let upper = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        assert_eq!(BlobId::parse(upper).expect("合法哈希").as_str(), upper.to_ascii_lowercase());
        assert!(BlobId::parse("abc").is_err());
        assert!(BlobId::parse(&"z".repeat(64)).is_err());
    }

    #[test]
    fn relative_path_is_fan_out() {
        let id = BlobId::from_bytes(b"nightferry");
        let path = id.relative_path();
        let parts: Vec<String> = path.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "sha256");
        assert_eq!(parts[1].len(), 2);
        assert_eq!(parts[2].len(), 2);
        assert_eq!(parts[3], id.as_str());
        assert_eq!(parts[1], &id.as_str()[..2]);
        assert_eq!(parts[2], &id.as_str()[62..]);
    }
}
