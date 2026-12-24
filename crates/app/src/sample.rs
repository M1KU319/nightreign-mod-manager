//! 演示数据：没有真实游戏的机器（macOS 开发机、CI）上，宿主用夹具平台和这三份示例整合包。
//!
//! 哈希来自 `.scratch/hashes.cjs`（HANDOFF.md 第 5 节）；N 网条目编号是占位值。
//! 存档不是硬编码的列表：它们真的写在夹具的存档目录里，再由宿主从磁盘读回来。

use std::{collections::BTreeSet, path::PathBuf};

use nightferry_domain::{BlobId, PackId, PackManifest, SaveName, VANILLA_SAVE};
use nightferry_platform::{fixture::FixturePlatform, Platform};

use crate::{
    host::platform_error,
    library::{Library, MemoryLibrary},
    Host,
};

/// 示例整合包的标识，顺序与界面里的一致。
pub const SAMPLE_PACK_IDS: [&str; 3] = ["with-friends", "solo-prep", "boss-practice"];

const WITH_FRIENDS: &str = r#"
[pack]
id = "with-friends"
name = "和好友联机"
version = "1.2.0"
description = "靠 Seamless Co-op 的好友邀请进房，不连官方服。"
game_version = "17890123"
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
sha256 = "820c42f295c6749166c6880accd69b6df2b562c799006fc34b49264fdb5d28cd"

[[mods]]
name = "夜雨"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 58
file_id = 5802
version = "2.0"
sha256 = "f80b54d4d590794c62a469009a30888cca486b367096f39f40b04f03f59bfb99"

[[mods]]
name = "地面对比度"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 77
file_id = 7703
version = "1.2"
sha256 = "8fc2de4c3f3dc23887be9f527616e421d12347ac35a731eee07d5d4ab3b774bf"

[[mods]]
name = "掉落物发光"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 90
file_id = 9004
version = "1.4"
sha256 = "59103516c15043ef248e6a73f8812d8fe096ffe1751913ff472ddf96a588f397"

[[mods]]
name = "界面缩放"
source = "nexus"
kind = "native"
entry = "uiscale.dll"
domain = "eldenringnightreign"
mod_id = 135
file_id = 13506
version = "0.7"
sha256 = "6d0dd713f4a79d005951af89bce1369161d3f3b5d6278cc0e21b4dbbaef3cdd6"

[[mods]]
name = "帧时间显示"
source = "nexus"
kind = "native"
entry = "frametime.dll"
domain = "eldenringnightreign"
mod_id = 148
file_id = 14807
version = "1.1"
sha256 = "48c01e890953f483832585690a3be5194530a8361f32dbb2eaf2bcb4f950b6a4"

[[mods]]
name = "帧率解锁"
source = "nexus"
kind = "native"
entry = "fpsunlock.dll"
domain = "eldenringnightreign"
mod_id = 112
file_id = 11205
version = "1.0"
sha256 = "5aae70cf23eb530afb3fe335571b1b73995c896028c1733b34f87f7ddb366083"

[[config]]
file = "config/nrsc_settings.ini"
mod = "Seamless Co-op (Nightreign)"
target = "nrsc_settings.ini"
"#;

const SOLO_PREP: &str = r#"
[pack]
id = "solo-prep"
name = "单人备战"
version = "0.4.0"
game_version = "17890123"
me3_version = "0.14.0"

[[mods]]
name = "遗物提示"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 41
file_id = 4101
version = "0.9"
sha256 = "69811f38bf05ec66589303dd848f72250e1035ee20ba0426509912fec789c7ff"

[[mods]]
name = "地面对比度"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 77
file_id = 7703
version = "1.2"
sha256 = "8fc2de4c3f3dc23887be9f527616e421d12347ac35a731eee07d5d4ab3b774bf"

[[mods]]
name = "掉落物发光"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 90
file_id = 9004
version = "1.4"
sha256 = "59103516c15043ef248e6a73f8812d8fe096ffe1751913ff472ddf96a588f397"

[[mods]]
name = "界面缩放"
source = "nexus"
kind = "native"
entry = "uiscale.dll"
domain = "eldenringnightreign"
mod_id = 135
file_id = 13506
version = "0.7"
sha256 = "6d0dd713f4a79d005951af89bce1369161d3f3b5d6278cc0e21b4dbbaef3cdd6"

[[mods]]
name = "帧时间显示"
source = "nexus"
kind = "native"
entry = "frametime.dll"
domain = "eldenringnightreign"
mod_id = 148
file_id = 14807
version = "1.1"
sha256 = "48c01e890953f483832585690a3be5194530a8361f32dbb2eaf2bcb4f950b6a4"
"#;

const BOSS_PRACTICE: &str = r#"
[pack]
id = "boss-practice"
name = "Boss 练习"
version = "0.2.0"
game_version = "17890123"
me3_version = "0.14.0"

[[mods]]
name = "再战 Boss"
source = "nexus"
kind = "native"
entry = "reboss.dll"
domain = "eldenringnightreign"
mod_id = 160
file_id = 16008
version = "0.5"
sha256 = "e72e353174ad40949f03b668e734ac76ea36e34f9180baca5d7f460b8877674e"

[[mods]]
name = "练习模式"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 173
file_id = 17309
version = "0.3"
sha256 = "5a7153230a1a96b523c78d0f2b72d63ca5e03b8fb979e66fe66e0199d272aacd"

[[mods]]
name = "帧率解锁"
source = "nexus"
kind = "native"
entry = "fpsunlock.dll"
domain = "eldenringnightreign"
mod_id = 112
file_id = 11205
version = "1.0"
sha256 = "5aae70cf23eb530afb3fe335571b1b73995c896028c1733b34f87f7ddb366083"

[[mods]]
name = "练习模式补丁（自研）"
source = "bundled"
kind = "package"
path = "mods/practice-patch/"
"#;

const SAMPLE_MANIFESTS: [&str; 3] = [WITH_FRIENDS, SOLO_PREP, BOSS_PRACTICE];

/// 演示环境里本地库已有的对象。故意缺「夜雨」和「练习模式」，这样校验和安装计划才有东西可看。
const SAMPLE_LIBRARY: [&str; 8] = [
    "820c42f295c6749166c6880accd69b6df2b562c799006fc34b49264fdb5d28cd",
    "69811f38bf05ec66589303dd848f72250e1035ee20ba0426509912fec789c7ff",
    "8fc2de4c3f3dc23887be9f527616e421d12347ac35a731eee07d5d4ab3b774bf",
    "59103516c15043ef248e6a73f8812d8fe096ffe1751913ff472ddf96a588f397",
    "5aae70cf23eb530afb3fe335571b1b73995c896028c1733b34f87f7ddb366083",
    "6d0dd713f4a79d005951af89bce1369161d3f3b5d6278cc0e21b4dbbaef3cdd6",
    "48c01e890953f483832585690a3be5194530a8361f32dbb2eaf2bcb4f950b6a4",
    "e72e353174ad40949f03b668e734ac76ea36e34f9180baca5d7f460b8877674e",
];

/// 每个示例整合包绑一个存档（序号 1）；`solo-prep` 另有一个没绑定的旧存档（序号 2）。
const SAMPLE_SAVES: [(&str, u16, bool); 4] = [
    ("with-friends", 1, true),
    ("solo-prep", 1, true),
    ("solo-prep", 2, false),
    ("boss-practice", 1, true),
];

/// 在 `root` 下造一套演示环境，返回宿主。
pub fn sample_host(root: PathBuf) -> Result<Host, nightferry_contract::AppError> {
    let fixture = FixturePlatform::new(root).map_err(platform_error)?;
    let bindings = prepare_sample_saves(&fixture)?;
    let library = memory_library(&fixture)?;
    let mut host = Host::new(Box::new(fixture), sample_packs(), library, true);
    for (pack_id, name) in bindings {
        host.set_bound_save(&pack_id, Some(name))?;
    }
    Ok(host)
}

/// 演示环境的库：只记着有哪些对象，路径按约定算到夹具的数据目录下。
fn memory_library(fixture: &FixturePlatform) -> Result<Box<dyn Library>, nightferry_contract::AppError> {
    let root = fixture.app_data_dir().map_err(platform_error)?.join("library");
    Ok(Box::new(MemoryLibrary::new(sample_library(), root)))
}

pub(crate) fn sample_packs() -> Vec<PackManifest> {
    SAMPLE_MANIFESTS
        .iter()
        .map(|text| PackManifest::from_toml(text).expect("示例清单应当合法"))
        .collect()
}

pub(crate) fn sample_library() -> BTreeSet<BlobId> {
    SAMPLE_LIBRARY
        .iter()
        .map(|hash| BlobId::parse(hash).expect("示例哈希"))
        .collect()
}

/// 把示例存档写进夹具的存档目录，返回每个整合包绑定的存档。
pub(crate) fn prepare_sample_saves(fixture: &FixturePlatform) -> Result<Vec<(String, SaveName)>, nightferry_contract::AppError> {
    // 夹具只写了原版存档本身，这里补上它的伴随备份。
    fixture
        .write_save(&format!("{VANILLA_SAVE}.bak"), &sample_save_bytes("bak"))
        .map_err(platform_error)?;

    let mut bindings = Vec::new();
    for (pack_id, sequence, bind) in SAMPLE_SAVES {
        let name = SaveName::generate(&PackId::new(pack_id).expect("示例标识"), sequence).expect("示例序号");
        fixture
            .write_save(name.as_str(), &sample_save_bytes(name.as_str()))
            .map_err(platform_error)?;
        fixture
            .write_save(&name.backup_companion(), &sample_save_bytes("bak"))
            .map_err(platform_error)?;
        if bind {
            bindings.push((pack_id.to_owned(), name));
        }
    }
    Ok(bindings)
}

fn sample_save_bytes(label: &str) -> Vec<u8> {
    let mut bytes = format!("{label}\n").into_bytes();
    bytes.resize(2048, 0);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightferry_platform::fixture::FIXTURE_BUILD_ID;

    #[test]
    fn sample_manifests_match_the_fixture_versions() {
        for text in SAMPLE_MANIFESTS {
            let manifest = PackManifest::from_toml(text).expect("示例清单应当合法");
            assert_eq!(manifest.pack.game_version, FIXTURE_BUILD_ID);
            assert_eq!(manifest.pack.me3_version, FIXTURE_ME3_VERSION);
        }
    }

    const FIXTURE_ME3_VERSION: &str = "0.14.0";
}
