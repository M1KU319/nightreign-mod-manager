//! 只读统计模组的原始记录。局末、装备补写和赞赏可能多次更新同一路径。
//! 先以 Steam 账号和对局编号写入战绩，再通知界面，避免重启后重复弹出。
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::PathBuf,
    time::SystemTime,
};

use nightferry_contract::{AppError, AppEvent, MatchSource};

use super::{Archive, Host, invalid, io_error, meter_format, now_ms, read_limited};

type Stamp = (SystemTime, u64);
const BATCH: usize = 8;

#[derive(Default)]
struct Scan {
    files: Vec<(PathBuf, Stamp)>,
    error: Option<AppError>,
}

pub(super) struct MeterWatch {
    account: String,
    opened_at: i64,
    seen: BTreeMap<PathBuf, Stamp>,
}

impl Default for MeterWatch {
    fn default() -> Self {
        Self {
            account: String::new(),
            opened_at: now_ms(),
            seen: BTreeMap::new(),
        }
    }
}

impl MeterWatch {
    fn pending(&mut self, id: &str, roots: BTreeSet<PathBuf>) -> Scan {
        if self.account != id {
            if !self.account.is_empty() {
                self.opened_at = now_ms();
            }
            self.account = id.to_owned();
            self.seen.clear();
        }
        let mut scan = Scan::default();
        let mut present = BTreeSet::new();
        for root in roots {
            let entries = match fs::read_dir(&root) {
                Ok(entries) => entries,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => {
                    // 外部整合包的目录失效时，仍要接收内置模组的结算。
                    scan.error = Some(io_error("无法读取 DamageMeter 的 Records 目录", e));
                    continue;
                }
            };
            for file in entries {
                let file = match file {
                    Ok(file) => file,
                    Err(e) => {
                        scan.error = Some(io_error("无法检查伤害记录", e));
                        continue;
                    }
                };
                let name = file.file_name();
                let name = name.to_string_lossy();
                if !name.starts_with("run-") || !name.ends_with(".json") {
                    continue;
                }
                let Ok(metadata) = file.metadata() else {
                    continue;
                };
                if !metadata.is_file() {
                    continue;
                }
                let Ok(modified) = metadata.modified() else {
                    continue;
                };
                let stamp = (modified, metadata.len());
                let path = file.path();
                present.insert(path.clone());
                if self.seen.get(&path) != Some(&stamp) {
                    scan.files.push((path, stamp));
                }
            }
        }
        self.seen.retain(|path, _| present.contains(path));
        // 首次接入可能有数百局历史，先处理最新一局，每次只读一小批。
        scan.files
            .sort_by_key(|(_, stamp)| std::cmp::Reverse(stamp.0));
        scan.files.truncate(BATCH);
        scan
    }
}

impl Host {
    pub(super) fn poll_meter(&mut self, id: &str) -> Result<(), AppError> {
        let roots = self.meter_roots(id)?;
        let Scan { files, mut error } = self.matches.meter.pending(id, roots);
        if files.is_empty() {
            return error.map_or(Ok(()), Err);
        }
        let root = self.match_root(id)?;
        let mut archive = Archive::load(&root)?;
        let mut processed = Vec::new();
        let mut latest = None;
        let mut changed = false;
        for (path, stamp) in files {
            let parsed = if stamp.1 > meter_format::MAX_BYTES {
                Err("单局统计文件超过 4 MiB".into())
            } else {
                match read_limited(&path, meter_format::MAX_BYTES) {
                    // Windows 下写入方仍可能持有文件。下次轮询重新尝试。
                    Err(_) => continue,
                    Ok(bytes) => meter_format::parse(&bytes, id),
                }
            };
            processed.push((path, stamp));
            let record = match parsed {
                Ok(Some(value)) => value,
                Ok(None) => continue,
                Err(message) => {
                    error = Some(invalid(format!("DamageMeter 记录无法导入，{message}")));
                    continue;
                }
            };
            if archive.removed_meter_ids.contains(&record.match_id) {
                continue;
            }
            if let Some(old) = archive
                .records
                .iter_mut()
                .find(|m| m.match_id == record.match_id)
            {
                if old.source == MatchSource::DamageMeter && *old != record {
                    *old = record;
                    changed = true;
                }
                continue;
            }
            // 模组会在启动时补写以前的记录。历史只入账，不唤起主窗口。
            let end = record.finished_unix_ms;
            if end >= self.matches.meter.opened_at - 1_000
                && end >= now_ms() - 180_000
                && latest.as_ref().is_none_or(|(time, _)| end > *time)
            {
                latest = Some((end, record.match_id.clone()));
            }
            archive.records.push(record);
            changed = true;
        }
        if changed {
            self.save_dir()?;
            archive.write(&root)?;
            let event = match latest {
                Some((_, match_id)) => AppEvent::Settlement {
                    steam_id: id.into(),
                    match_id: Some(match_id),
                },
                None => AppEvent::MatchesChanged {
                    steam_id: id.into(),
                },
            };
            self.emit(event);
        }
        self.matches.meter.seen.extend(processed);
        error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test_support::{steam_host, temp_root, watched_host};
    use nightferry_contract::{
        DeleteMatchRequest, MatchHistory, MatchHistoryRequest, SaveMatchRequest,
    };
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex, atomic::Ordering};

    const ACCOUNT: &str = "76561198000000000";
    const EXAMPLE: &[u8] = include_bytes!("../../../../../desktop/harness/run-example.json");

    fn run(end_seconds: i64) -> Value {
        let mut run: Value = serde_json::from_slice(EXAMPLE).unwrap();
        run["startedAt"] = json!(end_seconds - run["durationMs"].as_i64().unwrap() / 1000);
        run
    }

    fn write(host: &Host, filename: &str, run: &Value) -> PathBuf {
        let dir = host.match_root(ACCOUNT).unwrap().join("meter/Records");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(filename);
        fs::write(&path, serde_json::to_vec(run).unwrap()).unwrap();
        path
    }

    fn history(host: &Host) -> MatchHistory {
        host.match_history(&MatchHistoryRequest {
            steam_id: ACCOUNT.into(),
        })
        .unwrap()
    }

    fn settlement(run: &Value) -> AppEvent {
        AppEvent::Settlement {
            steam_id: ACCOUNT.into(),
            match_id: Some(format!("meter-{}-{}", run["startedAt"], run["serial"])),
        }
    }

    fn refresh() -> AppEvent {
        AppEvent::MatchesChanged {
            steam_id: ACCOUNT.into(),
        }
    }

    #[test]
    fn broken_external_directory_does_not_block_a_new_result() {
        let (mut host, _, _) = watched_host("meter-broken-root");
        let path = write(&host, "run-42.json", &run(now_ms() / 1000));
        let dir = path.parent().unwrap().to_owned();
        let invalid = dir.join("not-a-directory");
        fs::write(&invalid, b"not a directory").unwrap();
        let scan = host
            .matches
            .meter
            .pending(ACCOUNT, BTreeSet::from([invalid, dir]));
        assert!(scan.error.is_some());
        assert_eq!(scan.files.len(), 1);
        assert_eq!(scan.files[0].0, path);
    }

    #[test]
    fn each_new_round_opens_once_while_game_is_still_running() {
        let (mut host, running, events) = watched_host("meter-rounds");
        running.store(true, Ordering::SeqCst);
        host.watch_match_session();
        host.poll_matches();
        events.lock().unwrap().clear(); // 忽略启动游戏的状态通知。
        let now = now_ms() / 1000;
        host.matches.meter.opened_at -= 60_000;
        let first = run(now - 30);
        let path = write(&host, "run-42.json", &first);
        host.poll_matches();
        host.poll_matches();
        // 同一局被模组另存后仍只能结算一次。
        write(&host, "run-copy.json", &first);
        host.poll_matches();
        assert_eq!(*events.lock().unwrap(), [settlement(&first)]);
        assert_eq!(fs::read(path).unwrap(), serde_json::to_vec(&first).unwrap());
        let mut second = run(now);
        second["serial"] = json!(43);
        second["outcome"] = json!("defeat");
        write(&host, "run-43.json", &second);
        host.poll_matches();
        host.poll_matches();
        assert_eq!(
            *events.lock().unwrap(),
            [settlement(&first), settlement(&second)]
        );
        let h = history(&host);
        assert_eq!(h.matches.len(), 2);
        assert_eq!((h.stats.victories, h.stats.defeats), (1, 1));
        assert_eq!(
            (h.stats.personal_damage, h.stats.personal_damage_taken),
            (48_000, 4_800)
        );
        assert_eq!(h.matches[0].record.source, MatchSource::DamageMeter);
    }

    #[test]
    fn backfill_refreshes_history_without_a_popup_even_when_files_are_new() {
        let (mut host, _, events) = watched_host("meter-backfill");
        let now = now_ms() / 1000;
        write(&host, "run-recent.json", &run(now - 30));
        write(&host, "run-old.json", &run(now - 3600));
        host.poll_matches();
        host.poll_matches();
        assert_eq!(history(&host).matches.len(), 2);
        assert_eq!(*events.lock().unwrap(), [refresh()]);
    }

    #[test]
    fn waits_for_a_finished_run_with_this_accounts_local_player() {
        let (mut host, _, events) = watched_host("meter-pending");
        let complete = run(now_ms() / 1000);
        let mut foreign = complete.clone();
        // 当前账号也在队伍里，但这份记录来自队友。
        foreign["players"][0]["local"] = json!(true);
        foreign["players"][1]["local"] = json!(false);
        let foreign_path = write(&host, "run-foreign.json", &foreign);
        fs::write(foreign_path.with_file_name("run-current.json"), b"{").unwrap();
        host.poll_matches();
        assert!(history(&host).matches.is_empty());
        assert!(events.lock().unwrap().is_empty());
        let mut pending = complete.clone();
        pending["finished"] = json!(false);
        write(&host, "run-current.json", &pending);
        host.poll_matches();
        assert!(history(&host).matches.is_empty());
        assert!(events.lock().unwrap().is_empty());
        write(&host, "run-current.json", &complete);
        host.poll_matches();
        assert_eq!(*events.lock().unwrap(), [settlement(&complete)]);
        assert_eq!(history(&host).matches.len(), 1);
    }

    #[test]
    fn late_teammate_data_updates_both_charts_without_reopening() {
        let (mut host, _, events) = watched_host("meter-late");
        let complete = run(now_ms() / 1000);
        let mut partial = complete.clone();
        partial["players"][2]["synced"] = json!(false);
        write(&host, "run-current.json", &partial);
        host.poll_matches();
        let h = history(&host);
        let report = &h.matches[0];
        assert_eq!((report.team_damage, report.team_damage_taken), (None, None));
        assert_eq!(
            (report.recorded_damage, report.recorded_damage_taken),
            (60_000, 3_900)
        );
        assert_eq!(report.shares_permille, [None; 3]);
        assert_eq!(report.taken_shares_permille, [None; 3]);
        write(&host, "run-current.json", &complete);
        host.poll_matches();
        host.poll_matches();
        assert_eq!(*events.lock().unwrap(), [settlement(&complete), refresh()]);
        let h = history(&host);
        assert_eq!(h.matches.len(), 1);
        let report = &h.matches[0];
        assert_eq!(
            (report.team_damage, report.team_damage_taken),
            (Some(72_000), Some(6_000))
        );
        assert_eq!(report.shares_permille, [Some(333), Some(500), Some(167)]);
        assert_eq!(
            report.taken_shares_permille,
            [Some(400), Some(250), Some(350)]
        );
    }

    #[test]
    fn corrections_and_deletions_survive_rewrites_and_restart() {
        let root = temp_root("meter-restart");
        let login = Arc::new(Mutex::new(Some(ACCOUNT.into())));
        let mut host = steam_host(root.clone(), login.clone());
        let mut run = run(now_ms() / 1000);
        let path = write(&host, "run-42.json", &run);
        host.poll_matches();
        let record = history(&host).matches.remove(0).record;
        let mut result = record.result;
        result.players[0].damage = Some(45_000);
        host.save_match(
            ACCOUNT,
            &SaveMatchRequest {
                match_id: Some(record.match_id.clone()),
                finished_unix_ms: None,
                result,
            },
        )
        .unwrap();
        run["players"][1]["damage"] = json!(123);
        write(&host, "run-42.json", &run);
        host.poll_matches();
        let h = history(&host);
        assert_eq!(h.matches[0].record.source, MatchSource::Corrected);
        assert_eq!(h.stats.personal_damage, 45_000);
        host.delete_match(
            ACCOUNT,
            &DeleteMatchRequest {
                match_id: record.match_id,
            },
        )
        .unwrap();
        drop(host);
        let mut host = steam_host(root, login);
        assert!(path.is_file());
        host.poll_matches();
        assert!(history(&host).matches.is_empty());
    }

    #[test]
    fn malformed_file_does_not_block_good_file_or_repeat_warnings() {
        let (mut host, _, events) = watched_host("meter-partial-write");
        let complete = run(now_ms() / 1000);
        let path = write(&host, "run-current.json", &complete);
        fs::write(path.with_file_name("run-bad.json"), b"{oops}").unwrap();
        host.poll_matches();
        host.poll_matches();
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert!(events.contains(&settlement(&complete)));
        assert!(events.iter().any(
            |e| matches!(e, AppEvent::MatchImportFailed { steam_id, .. } if steam_id == ACCOUNT)
        ));
        assert_eq!(history(&host).matches.len(), 1);
    }
}
