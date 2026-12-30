//! 按游戏内相对路径判定资源冲突。切换开关时只筛选缓存，不重复遍历大包。
use super::{Host, PackState, source::checked_metadata};
use nightferry_domain::{Issue, ModKind, Severity};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Default)]
pub(crate) struct Conflicts {
    pairs: Vec<(String, String, String)>,
    incomplete: bool,
}

pub(super) fn files(root: &Path) -> (BTreeSet<String>, bool) {
    let mut files = BTreeSet::new();
    let mut pending = vec![(root.to_path_buf(), String::new(), 0usize)];
    let mut budget = 50_000usize;
    let mut incomplete = false;
    while let Some((dir, base, depth)) = pending.pop() {
        if checked_metadata(&dir).is_err() || depth > 24 {
            incomplete = true;
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            incomplete = true;
            continue;
        };
        for entry in entries {
            if budget == 0 {
                return (files, true);
            }
            budget -= 1;
            let Ok(entry) = entry else {
                incomplete = true;
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                incomplete = true;
                continue;
            };
            let name = format!("{}{}", base, entry.file_name().to_string_lossy().to_lowercase());
            if kind.is_file() {
                files.insert(name);
            } else if kind.is_dir() {
                pending.push((entry.path(), format!("{name}/"), depth + 1));
            } else {
                incomplete = true;
            }
        }
    }
    (files, incomplete)
}

impl Host {
    fn find_conflicts(&self, pack: &PackState) -> Conflicts {
        let mut result = Conflicts::default();
        let Some(data) = self.packs_dir.as_deref().and_then(Path::parent) else {
            return result;
        };
        let packages = pack
            .manifest
            .mods
            .iter()
            .filter(|m| m.kind == ModKind::Package)
            .collect::<Vec<_>>();
        if packages.len() < 2
            || !packages
                .iter()
                .any(|m| m.path.as_deref().is_some_and(|p| p.starts_with("local/")))
        {
            return result;
        }
        let mut paths = BTreeMap::<String, Vec<usize>>::new();
        let mut pairs = BTreeSet::new();
        for (index, entry) in packages.iter().enumerate() {
            let Ok(root) = self.mod_root(pack.manifest.pack.id.as_str(), data, entry) else {
                continue;
            };
            if !root.is_dir() {
                continue;
            }
            let (names, incomplete) = files(&root);
            result.incomplete |= incomplete;
            for name in names {
                if paths.len() > 150_000 || result.pairs.len() > 512 {
                    result.incomplete = true;
                    return result;
                }
                let owners = paths.entry(name.clone()).or_default();
                for &other in owners.iter() {
                    if pairs.insert((other, index)) {
                        result
                            .pairs
                            .push((packages[other].name.clone(), entry.name.clone(), name.clone()));
                    }
                }
                owners.push(index);
            }
        }
        result
    }

    pub(in crate::host) fn local_issues(&self, pack: &PackState, issues: &mut Vec<Issue>) {
        let conflicts = pack.conflicts.get_or_init(|| self.find_conflicts(pack));
        let enabled = pack
            .manifest
            .enabled_mods()
            .map(|m| m.name.as_str())
            .collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::new();
        for (a, b, file) in &conflicts.pairs {
            if !enabled.contains(a.as_str()) || !enabled.contains(b.as_str()) {
                continue;
            }
            for (name, other) in [(a, b), (b, a)] {
                if seen.insert(name) {
                    issues.push(Issue {
                        code: "mod-overlap",
                        severity: Severity::Warning,
                        subject: Some(name.clone()),
                        message: format!("{file} 与「{other}」重叠"),
                        hint: Some("必要时停用其中一个。资源文件不会自动合并。".into()),
                    });
                }
            }
        }
        if conflicts.incomplete {
            issues.push(Issue {
                code: "conflict-incomplete",
                severity: Severity::Warning,
                subject: None,
                message: "部分目录无法完整检查，请手动核对模组冲突。".into(),
                hint: None,
            });
        }
    }
}
