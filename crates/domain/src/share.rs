//! 分享码。
//!
//! 分享码是清单的压缩文本，可以直接粘贴到聊天窗口：
//!
//! ```text
//! NF1.<base64url(4 字节校验 + deflate(JSON))>
//! ```
//!
//! 清单里只有来源和哈希，没有文件；随包 Mod 的文件不在分享码里。

use std::io::{Read, Write};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::manifest::{ManifestError, PackManifest};

/// 分享码前缀，`NF1` 表示夜渡分享码第 1 版。
pub const SHARE_PREFIX: &str = "NF1.";

const PAYLOAD_VERSION: u32 = 1;
/// 解压上限，防止伪造的分享码撑爆内存。
const MAX_INFLATED: usize = 4 * 1024 * 1024;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ShareError {
    #[error("分享码为空")]
    Empty,
    #[error("这不是夜渡的分享码：应以 {SHARE_PREFIX} 开头")]
    Prefix,
    #[error("分享码不完整或含有无法识别的字符")]
    Encoding,
    #[error("分享码校验失败，可能粘贴不全")]
    Checksum,
    #[error("分享码内容过大")]
    TooLarge,
    #[error("分享码内容无法解析：{0}")]
    Corrupt(String),
    #[error("分享码里的清单不合法：{0}")]
    Manifest(#[from] ManifestError),
}

#[derive(Serialize, Deserialize)]
struct SharePayload {
    v: u32,
    manifest: PackManifest,
}

/// 把清单编码成分享码。
pub fn encode_share_code(manifest: &PackManifest) -> Result<String, ShareError> {
    manifest.validate()?;
    let json = serde_json::to_vec(&SharePayload { v: PAYLOAD_VERSION, manifest: manifest.clone() })
        .map_err(|e| ShareError::Corrupt(e.to_string()))?;
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&json).map_err(|e| ShareError::Corrupt(e.to_string()))?;
    let compressed = encoder.finish().map_err(|e| ShareError::Corrupt(e.to_string()))?;
    let checksum = Sha256::digest(&compressed);
    let mut body = Vec::with_capacity(4 + compressed.len());
    body.extend_from_slice(&checksum[..4]);
    body.extend_from_slice(&compressed);
    Ok(format!("{SHARE_PREFIX}{}", URL_SAFE_NO_PAD.encode(body)))
}

/// 解码分享码。文本里的空白（换行、空格）会被忽略。
pub fn decode_share_code(text: &str) -> Result<PackManifest, ShareError> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Err(ShareError::Empty);
    }
    let body = compact.strip_prefix(SHARE_PREFIX).ok_or(ShareError::Prefix)?;
    let bytes = URL_SAFE_NO_PAD
        .decode(body.trim_end_matches('='))
        .map_err(|_| ShareError::Encoding)?;
    let (checksum, compressed) = bytes.split_at_checked(4).ok_or(ShareError::Encoding)?;
    if Sha256::digest(compressed)[..4] != *checksum {
        return Err(ShareError::Checksum);
    }
    let mut json = Vec::new();
    DeflateDecoder::new(compressed)
        .take((MAX_INFLATED + 1) as u64)
        .read_to_end(&mut json)
        .map_err(|_| ShareError::Corrupt("压缩数据损坏".into()))?;
    if json.len() > MAX_INFLATED {
        return Err(ShareError::TooLarge);
    }
    let payload: SharePayload =
        serde_json::from_slice(&json).map_err(|_| ShareError::Corrupt("不是合法的清单".into()))?;
    if payload.v != PAYLOAD_VERSION {
        return Err(ShareError::Corrupt(format!("不支持的分享码版本 {}", payload.v)));
    }
    payload.manifest.validate()?;
    Ok(payload.manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = r#"
[pack]
id = "my-pack"
name = "我的整合包"
version = "1.0.0"
game = "nightreign"
game_version = "1.03.5"
me3_version = "0.14.0"

[[mods]]
name = "Seamless Co-op (Nightreign)"
source = "nexus"
kind = "native"
entry = "nrsc.dll"
domain = "eldenringnightreign"
mod_id = 3
file_id = 12345
version = "1.13"
sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
"#;

    fn manifest() -> PackManifest {
        PackManifest::from_toml(DRAFT).expect("解析")
    }

    #[test]
    fn round_trips() {
        let code = encode_share_code(&manifest()).expect("编码");
        assert!(code.starts_with(SHARE_PREFIX));
        assert!(code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'));
        assert!(code.len() < 2000, "分享码应当能放进一条聊天消息，实际 {} 字符", code.len());
        assert_eq!(decode_share_code(&code).expect("解码"), manifest());
    }

    #[test]
    fn tolerates_whitespace_from_chat() {
        let code = encode_share_code(&manifest()).expect("编码");
        let wrapped = format!("  {}\n{}\n ", &code[..20], &code[20..]);
        assert_eq!(decode_share_code(&wrapped).expect("解码"), manifest());
    }

    #[test]
    fn detects_truncation_and_corruption() {
        let code = encode_share_code(&manifest()).expect("编码");
        let truncated = &code[..code.len() - 10];
        assert!(matches!(decode_share_code(truncated), Err(ShareError::Checksum | ShareError::Encoding)));
        let mut flipped: Vec<char> = code.chars().collect();
        let last = flipped.len() - 1;
        flipped[last] = if flipped[last] == 'A' { 'B' } else { 'A' };
        let flipped: String = flipped.into_iter().collect();
        assert!(matches!(decode_share_code(&flipped), Err(ShareError::Checksum | ShareError::Encoding)));
    }

    #[test]
    fn rejects_foreign_text() {
        assert_eq!(decode_share_code(""), Err(ShareError::Empty));
        assert_eq!(decode_share_code("   \n "), Err(ShareError::Empty));
        assert_eq!(decode_share_code("https://example.com"), Err(ShareError::Prefix));
        assert_eq!(decode_share_code("NF1.!!!!"), Err(ShareError::Encoding));
        assert_eq!(decode_share_code("NF1."), Err(ShareError::Encoding));
    }

    #[test]
    fn refuses_to_encode_an_invalid_manifest() {
        let mut bad = manifest();
        bad.pack.name = "  ".into();
        assert!(matches!(encode_share_code(&bad), Err(ShareError::Manifest(_))));
    }
}
