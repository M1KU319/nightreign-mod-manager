//! 预览和提交使用同一份判定，前端不负责猜测哪个文件会被更新。
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::Ordering,
};

use nightferry_contract::{
    InstallLocalModsRequest, LocalChange, LocalItem, LocalOverlap, LocalPreview, LocalTarget, ModKind as Kind,
};
use nightferry_domain::{ModEntry, ModKind, PackManifest, SourceKind};

use super::{
    LocalImportJob, PreparedImport, Result, app_error,
    recognize::{Candidate, Found},
};

fn same_slot(old: &ModEntry, new: &ModEntry) -> bool {
    old.name.trim().to_lowercase() == new.name.trim().to_lowercase()
        || matches!((&old.entry,&new.entry),(Some(a),Some(b)) if a.eq_ignore_ascii_case(b))
}

// 清单里的哈希只代表导入当时的内容。配置可能被改过，文件也可能损坏。
// 只有清单哈希相同，才逐个核对这次准备导入的文件。忽略插件后来生成的日志。
fn matches_copy(job: &LocalImportJob, candidate: &Candidate, root: &Path) -> bool {
    if !super::source::checked_metadata(root).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let mut buf = [0u8; 64 * 1024];
    for (name, &(len, expected)) in &candidate.files {
        let path = root.join(name);
        for dir in path.ancestors().skip(1).take_while(|p| *p != root) {
            if !super::source::checked_metadata(dir).is_ok_and(|m| m.is_dir()) {
                return false;
            }
        }
        if !super::source::checked_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == len) {
            return false;
        }
        let Ok(file) = File::open(path) else { return false };
        let mut input = file.take(len + 1);
        let mut hash = Sha256::new();
        loop {
            if job.cancel.load(Ordering::Relaxed) {
                return false;
            }
            match input.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hash.update(&buf[..n]),
                Err(_) => return false,
            }
        }
        if <[u8; 32]>::from(hash.finalize()) != expected {
            return false;
        }
    }
    true
}

fn change(job: &LocalImportJob, candidate: &Candidate, pack: &super::Installed) -> LocalChange {
    let mut change = LocalChange::default();
    let new = &candidate.entry;
    for (old, root) in pack.manifest.mods.iter().zip(&pack.roots) {
        let identical = || {
            old.kind == new.kind
                && old.source == SourceKind::Bundled
                && old.sha256 == new.sha256
                && root
                    .as_deref()
                    .is_some_and(|path| matches_copy(job, candidate, path))
        };
        if same_slot(old, new) {
            if change.replaces.is_some()
                || old.kind != new.kind
                || old.source != SourceKind::Bundled
                || !old.path.as_deref().is_some_and(|s| s.starts_with("local/"))
            {
                change.blocked = Some(format!("与「{}」重名，无法自动替换。请选择新整合包。", old.name));
            }
            change.replaces = Some(old.name.clone());
            change.identical = change.blocked.is_none() && identical();
        } else if change.replaces.is_none() && !change.identical && identical() {
            change.identical = true;
        }
    }
    change
}

pub(super) fn preview(job: &LocalImportJob, found: &Found) -> Result<LocalPreview> {
    let mut items = Vec::<LocalItem>::new();
    let mut seen = BTreeMap::<String, Vec<usize>>::new();
    for (i, item) in found.items.iter().enumerate() {
        let native = item.entry.kind == ModKind::Native;
        let mut overlaps = Vec::new();
        let mut linked = BTreeSet::new();
        for file in item.files.keys() {
            if item.entry.entry.as_ref().is_some_and(|dll| dll != file) {
                continue;
            }
            let owners = seen.entry(file.to_lowercase()).or_default();
            for &j in owners.iter() {
                if linked.insert(j) {
                    overlaps.push(LocalOverlap {
                        index: j as u32,
                        file: file.clone(),
                    });
                    items[j].overlaps.push(LocalOverlap {
                        index: i as u32,
                        file: file.clone(),
                    });
                }
            }
            owners.push(i);
        }
        items.push(LocalItem {
            name: item.entry.name.clone(),
            origin: item.origin.clone(),
            files: item.files.len() as u32,
            bytes: item.bytes,
            entry: item.entry.entry.clone(),
            enabled: item.entry.enabled,
            overlaps,
            kind: if native { Kind::Native } else { Kind::Package },
        });
    }
    let mut warnings = found.warnings.clone();
    let has_assets = found.items.iter().any(|i| i.entry.kind == ModKind::Package);
    let mut targets = Vec::new();
    for pack in &job.installed {
        let mut changes = Vec::new();
        for item in &found.items {
            if job.cancel.load(Ordering::Relaxed) {
                return Err(super::cancelled());
            }
            changes.push(change(job, item, pack));
        }
        // 一次遍历每个已有资源目录，避免对大包中的每个候选文件重复查询磁盘。
        if has_assets {
            for (entry, root) in pack.manifest.mods.iter().zip(&pack.roots) {
                if job.cancel.load(Ordering::Relaxed) {
                    return Err(super::cancelled());
                }
                if !entry.enabled || entry.kind != ModKind::Package {
                    continue;
                }
                let Some(root) = root.as_ref().filter(|p| p.is_dir()) else {
                    continue;
                };
                let (paths, incomplete) = super::conflicts::files(root);
                if incomplete && warnings.len() < 12 {
                    warnings.push(format!("「{}」的部分文件未能核对，请留意资源冲突。", entry.name));
                }
                let mut reported = BTreeSet::new();
                for file in paths {
                    let Some(indices) = seen.get(&file) else {
                        continue;
                    };
                    for &i in indices {
                        let change = &mut changes[i];
                        if items[i].kind == Kind::Package
                            && !change.identical
                            && change.replaces.as_ref() != Some(&entry.name)
                            && reported.insert(i)
                            && change.conflicts.len() < 4
                        {
                            change
                                .conflicts
                                .push(format!("{} 与「{}」重叠", file, entry.name));
                        }
                    }
                }
            }
        }
        targets.push(LocalTarget {
            pack_id: pack.manifest.pack.id.to_string(),
            changes,
        });
    }
    Ok(LocalPreview {
        scan_id: job.id.clone(),
        name: found.name.clone(),
        pack_id: found.meta.as_ref().map(|m| m.id.to_string()),
        version: found.meta.as_ref().map(|m| m.version.clone()),
        items,
        targets,
        warnings,
    })
}

pub(super) struct Selection {
    pub keep: BTreeSet<usize>,
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
}

impl PreparedImport {
    pub(super) fn apply(
        &self,
        req: &InstallLocalModsRequest,
        pack: &mut PackManifest,
        batch: &str,
    ) -> Result<Selection> {
        let mut selected = Selection {
            keep: BTreeSet::new(),
            added: 0,
            updated: 0,
            skipped: 0,
        };
        let indices = req.indices.iter().map(|i| *i as usize).collect::<BTreeSet<_>>();
        if indices.is_empty()
            || indices.len() != req.indices.len()
            || indices.last().is_some_and(|i| *i >= self.found.items.len())
        {
            return Err(app_error("local-selection", "请重新选择要导入的模组。"));
        }
        let target = self
            .preview
            .targets
            .iter()
            .find(|t| Some(&t.pack_id) == req.pack_id.as_ref());
        let mut replaced = BTreeSet::new();
        let mut confirm = false;
        for &i in &indices {
            let item = &self.preview.items[i];
            let change = target.map(|t| &t.changes[i]);
            if let Some(reason) = change.and_then(|c| c.blocked.as_ref()) {
                return Err(app_error("local-blocked", reason.clone()));
            }
            if change.is_some_and(|c| c.identical) {
                selected.skipped += 1;
                continue;
            }
            let mut entry = self.found.items[i].entry.clone();
            if entry.kind == ModKind::Native && !req.trust_native {
                return Err(app_error(
                    "local-trust",
                    "DLL 会在启动时执行。请只导入信任的模组。",
                ));
            }
            if item
                .overlaps
                .iter()
                .any(|o| indices.contains(&(o.index as usize)))
            {
                if entry.kind == ModKind::Native {
                    return Err(app_error("local-entry", "同名 DLL 只能选择一个版本。"));
                }
                confirm = true;
            }
            confirm |= change.is_some_and(|c| !c.conflicts.is_empty());
            entry.path = Some(format!("local/{batch}/{i}"));
            if let Some(name) = change.and_then(|c| c.replaces.as_ref()) {
                confirm = true;
                if !replaced.insert(name) {
                    return Err(app_error("local-entry", "同一模组有多个更新，请只选一个版本。"));
                }
                let old = pack
                    .mods
                    .iter_mut()
                    .find(|m| &m.name == name)
                    .ok_or_else(super::expired)?;
                entry.enabled = old.enabled;
                entry.name = old.name.clone();
                *old = entry;
                selected.updated += 1;
            } else {
                pack.mods.push(entry);
                selected.added += 1;
            }
            selected.keep.insert(i);
        }
        if selected.keep.is_empty() {
            return Err(app_error("local-identical", "所选模组已全部安装，文件内容相同。"));
        }
        if confirm && !req.confirm_changes {
            return Err(app_error("local-confirm", "请先确认将更新的模组和重叠文件。"));
        }
        // 界面会自动跳过相同内容。仅在本次更新完整覆盖新清单时采用其版本。
        let complete = (0..self.found.items.len())
            .all(|i| indices.contains(&i) || target.is_some_and(|t| t.changes[i].identical));
        if let Some(meta) = &self.found.meta
            && meta.id == pack.pack.id
            && complete
        {
            pack.pack.version = meta.version.clone();
            pack.pack.game_version = meta.game_version.clone();
            pack.pack.me3_version = meta.me3_version.clone();
        }
        pack.validate()
            .map_err(|e| app_error("local-manifest", format!("无法保存整合包。{e}")))?;
        Ok(selected)
    }
}
