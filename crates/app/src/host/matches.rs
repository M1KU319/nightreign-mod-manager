//! 本地战绩。只接收明确的结算结果，绝不把 me3 退出码当成一局游戏的胜负。

use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use nightferry_contract::{
    AppError, AppEvent, DeleteMatchRequest, MatchFile, MatchHistory, MatchHistoryRequest,
    MatchOutcome, MatchRecord, MatchReport, MatchResult, MatchSource, MatchStats, SaveMatchRequest,
};
use nightferry_domain::matches::summarize_damage;
use serde::{Deserialize, Serialize};

use super::{Host, app_error, io_error, now_ms, platform_error};

const MAX_FILE_BYTES: u64 = 32 * 1024;
const MAX_HISTORY_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Default)]
pub(super) struct MatchWatcher {
    session: Option<Session>,
    last_error: Option<(String, String)>,
}

struct Session {
    steam_id: String,
    started: Instant,
    seen_game: bool,
    stopped_polls: u8,
    recorded: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Archive {
    schema_version: u32,
    records: Vec<MatchRecord>,
}

fn invalid(message: impl Into<String>) -> AppError {
    app_error("match-invalid", message)
}

fn clean(value: &mut String, label: &str) -> Result<(), AppError> {
    *value = value.trim().to_owned();
    if value.is_empty() || value.chars().count() > 48 || value.chars().any(char::is_control) {
        return Err(invalid(format!("{label}需要 1 到 48 个有效字符")));
    }
    Ok(())
}

fn validate(result: &mut MatchResult, finished: i64) -> Result<(), AppError> {
    if finished <= 0 || finished > now_ms() + 300_000 {
        return Err(invalid("请检查结算时间"));
    }
    clean(&mut result.nightlord, "夜王或目标名称")?;
    if !(1..=6).contains(&result.players.len()) {
        return Err(invalid("每局需要 1 到 6 位玩家，第一位是自己"));
    }
    if result
        .duration_seconds
        .is_some_and(|n| !(1..=86400).contains(&n))
    {
        return Err(invalid("对局时长需在 1 秒到 24 小时之间，未知时请留空"));
    }
    for player in &mut result.players {
        clean(&mut player.name, "玩家名称")?;
        if let Some(name) = &mut player.nightfarer {
            clean(name, "角色名称")?;
        }
    }
    Ok(())
}

fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, std::io::Error> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "文件超过大小限制",
        ));
    }
    Ok(bytes)
}

impl Archive {
    fn load(root: &Path) -> Result<Self, AppError> {
        let bytes = match read_limited(&root.join("history.json"), MAX_HISTORY_BYTES) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    schema_version: 1,
                    records: vec![],
                });
            }
            Err(e) => return Err(io_error("无法读取战绩文件", e)),
        };
        let mut archive: Self = serde_json::from_slice(&bytes).map_err(|_| {
            app_error(
                "match-history-invalid",
                "战绩文件损坏，已保留原文件，请检查 history.json",
            )
        })?;
        if archive.schema_version != 1 {
            return Err(invalid("战绩文件来自不兼容的版本，已保留原文件"));
        }
        let mut ids = BTreeSet::new();
        for record in &mut archive.records {
            if !ids.insert(&record.match_id) || record.match_id.is_empty() {
                return Err(invalid("战绩文件中有重复或空的编号，已保留原文件"));
            }
            validate(&mut record.result, record.finished_unix_ms)?;
        }
        Ok(archive)
    }

    fn write(&self, root: &Path) -> Result<(), AppError> {
        let bytes = serde_json::to_vec(self).map_err(|e| invalid(e.to_string()))?;
        if bytes.len() as u64 > MAX_HISTORY_BYTES {
            return Err(invalid("战绩文件过大，原有记录已保留"));
        }
        crate::state::write_atomic(&root.join("history.json"), &bytes)
            .map_err(|e| io_error("战绩未保存，原文件已保留", e))
    }

    fn history(mut self, root: &Path, id: &str, saved_id: Option<String>) -> MatchHistory {
        self.records
            .sort_by_key(|a| std::cmp::Reverse(a.finished_unix_ms));
        let mut stats = MatchStats::default();
        let matches = self
            .records
            .into_iter()
            .map(|record| {
                match record.result.outcome {
                    MatchOutcome::Victory => stats.victories += 1,
                    MatchOutcome::Defeat => stats.defeats += 1,
                    MatchOutcome::Abandoned => stats.abandoned += 1,
                }
                if let Some(damage) = record.result.players[0].damage {
                    stats.personal_damage += u64::from(damage);
                    stats.recorded_matches += 1;
                    stats.best_damage = Some(stats.best_damage.unwrap_or_default().max(damage));
                }
                if let Some(taken) = record.result.players[0].damage_taken {
                    stats.personal_damage_taken += u64::from(taken);
                    stats.recorded_taken_matches += 1;
                    stats.best_damage_taken =
                        Some(stats.best_damage_taken.unwrap_or_default().max(taken));
                }
                let players = &record.result.players;
                let summary =
                    summarize_damage(&players.iter().map(|p| p.damage).collect::<Vec<_>>());
                let taken =
                    summarize_damage(&players.iter().map(|p| p.damage_taken).collect::<Vec<_>>());
                MatchReport {
                    record,
                    recorded_damage: summary.recorded,
                    team_damage: summary.total,
                    shares_permille: summary.shares_permille,
                    recorded_damage_taken: taken.recorded,
                    team_damage_taken: taken.total,
                    taken_shares_permille: taken.shares_permille,
                }
            })
            .collect();
        MatchHistory {
            steam_id: id.to_owned(),
            inbox_dir: root.join("inbox").to_string_lossy().into_owned(),
            matches,
            stats,
            saved_id,
        }
    }
}

impl Host {
    fn match_root(&self, id: &str) -> Result<PathBuf, AppError> {
        self.ensure_save_account(id)?;
        self.save_dir()?;
        let data = self.platform.app_data_dir().map_err(platform_error)?;
        Ok(data.join("matches").join(id))
    }

    pub fn match_history(&self, request: &MatchHistoryRequest) -> Result<MatchHistory, AppError> {
        let root = self.match_root(&request.steam_id)?;
        let archive = Archive::load(&root)?;
        fs::create_dir_all(root.join("inbox")).map_err(|e| io_error("无法创建结算收件目录", e))?;
        Ok(archive.history(&root, &request.steam_id, None))
    }

    pub fn save_match(
        &mut self,
        steam_id: &str,
        request: &SaveMatchRequest,
    ) -> Result<MatchHistory, AppError> {
        let root = self.match_root(steam_id)?;
        let mut archive = Archive::load(&root)?;
        let mut result = request.result.clone();
        let saved_id = if let Some(id) = &request.match_id {
            let record = archive
                .records
                .iter_mut()
                .find(|r| &r.match_id == id)
                .ok_or_else(|| app_error("match-not-found", "找不到要修改的战绩，请刷新"))?;
            let finished = request.finished_unix_ms.unwrap_or(record.finished_unix_ms);
            validate(&mut result, finished)?;
            record.finished_unix_ms = finished;
            record.result = result;
            if record.source == MatchSource::File {
                record.source = MatchSource::Corrected;
            }
            id.clone()
        } else {
            let now = now_ms();
            let finished = request.finished_unix_ms.unwrap_or(now);
            validate(&mut result, finished)?;
            let mut id = format!("manual-{now}");
            let mut suffix = 0;
            while archive.records.iter().any(|r| r.match_id == id) {
                suffix += 1;
                id = format!("manual-{now}-{suffix}");
            }
            archive.records.insert(
                0,
                MatchRecord {
                    match_id: id.clone(),
                    finished_unix_ms: finished,
                    source: MatchSource::Manual,
                    result,
                },
            );
            id
        };
        archive.write(&root)?;
        if request.match_id.is_none() {
            self.mark_recorded(steam_id);
        }
        Ok(archive.history(&root, steam_id, Some(saved_id)))
    }

    pub fn delete_match(
        &self,
        steam_id: &str,
        request: &DeleteMatchRequest,
    ) -> Result<MatchHistory, AppError> {
        let root = self.match_root(steam_id)?;
        let mut archive = Archive::load(&root)?;
        let pos = archive
            .records
            .iter()
            .position(|r| r.match_id == request.match_id)
            .ok_or_else(|| app_error("match-not-found", "找不到这条战绩，请刷新"))?;
        archive.records.remove(pos);
        archive.write(&root)?;
        Ok(archive.history(&root, steam_id, None))
    }

    pub(super) fn watch_match_session(&mut self) {
        self.matches.session = self.current_account.as_ref().map(|account| Session {
            steam_id: account.steam_id.clone(),
            started: Instant::now(),
            seen_game: false,
            stopped_polls: 0,
            recorded: false,
        });
    }

    fn mark_recorded(&mut self, id: &str) {
        if let Some(session) = self.matches.session.as_mut().filter(|s| s.steam_id == id) {
            session.recorded = true;
        }
    }

    /// 由桌面壳每秒调用。每份结算独立入账，一次启动可以打多局。
    pub fn poll_matches(&mut self) {
        let Some(id) = self.current_account.as_ref().map(|a| a.steam_id.clone()) else {
            self.matches.session = None;
            return;
        };
        match self.receive_matches(&id) {
            Ok(()) => self.matches.last_error = None,
            Err(error) => {
                let problem = (id.clone(), error.message.clone());
                if self.matches.last_error.as_ref() != Some(&problem) {
                    self.matches.last_error = Some(problem);
                    self.emit(AppEvent::MatchImportFailed {
                        steam_id: id.clone(),
                        message: error.message,
                    });
                }
            }
        }

        let Some(session) = &mut self.matches.session else {
            return;
        };
        if session.steam_id != id
            || (!session.seen_game && session.started.elapsed() > Duration::from_secs(300))
        {
            self.matches.session = None;
            return;
        }
        match self.platform.is_game_running() {
            Ok(true) => {
                let started = !session.seen_game;
                session.seen_game = true;
                session.stopped_polls = 0;
                if started {
                    self.emit(AppEvent::StateChanged {
                        reason: "game-started".into(),
                    });
                }
            }
            Ok(false) if session.seen_game => {
                session.stopped_polls += 1;
                if session.stopped_polls < 2 {
                    return;
                }
                let prompt = !session.recorded;
                self.matches.session = None;
                self.emit(AppEvent::StateChanged {
                    reason: "game-stopped".into(),
                });
                if prompt && self.save_dir().is_ok() {
                    self.emit(AppEvent::Settlement {
                        steam_id: id,
                        match_id: None,
                    });
                }
            }
            // 首次看到游戏进程前、或无法查询时，都不能推断游戏已结束。
            _ => session.stopped_polls = 0,
        }
    }

    fn receive_matches(&mut self, id: &str) -> Result<(), AppError> {
        let inbox = self
            .platform
            .app_data_dir()
            .map_err(platform_error)?
            .join("matches")
            .join(id)
            .join("inbox");
        let entries = match fs::read_dir(&inbox) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_error("无法读取结算收件目录", e)),
        };
        let mut files = Vec::new();
        for item in entries {
            let item = item.map_err(|e| io_error("无法读取结算文件", e))?;
            let path = item.path();
            if path.extension().is_some_and(|ext| ext == "json")
                && item.file_type().is_ok_and(|kind| kind.is_file())
            {
                files.push(path);
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        files.sort();
        let root = self.match_root(id)?;
        let mut archive = Archive::load(&root)?;
        let mut accepted = Vec::new();
        let mut latest = None;
        let mut error = None;
        for path in files {
            match import_file(&mut archive, id, &path) {
                Ok(new) => {
                    if let Some((finished, match_id)) = new
                        && latest.as_ref().is_none_or(|(time, _)| finished >= *time)
                    {
                        latest = Some((finished, match_id));
                    }
                    accepted.push(path);
                }
                Err(e) if error.is_none() => {
                    error = Some(invalid(format!(
                        "结算文件 {} 未导入，{}",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        e.message
                    )));
                }
                Err(_) => {}
            }
            if accepted.len() >= 32 {
                break;
            }
        }
        if let Some((_, match_id)) = latest {
            archive.write(&root)?;
            self.mark_recorded(id);
            self.emit(AppEvent::Settlement {
                steam_id: id.to_owned(),
                match_id: Some(match_id),
            });
        }
        // 成功写入后才归档原始文件。中途退出时重读同一编号不会重复计数。
        for path in accepted {
            let mut done = path.with_extension("json.done");
            if done.exists() {
                done = path.with_extension(format!("json.{}.done", now_ms()));
            }
            fs::rename(&path, done).map_err(|e| io_error("战绩已保存，但无法标记收件文件", e))?;
        }
        error.map_or(Ok(()), Err)
    }
}

fn import_file(
    archive: &mut Archive,
    id: &str,
    path: &Path,
) -> Result<Option<(i64, String)>, AppError> {
    let bytes = read_limited(path, MAX_FILE_BYTES).map_err(|e| io_error("无法读取", e))?;
    let mut input: MatchFile =
        serde_json::from_slice(&bytes).map_err(|_| invalid("请检查 JSON 格式和必填字段"))?;
    if input.schema_version != 1 || input.steam_id != id {
        return Err(invalid("请检查格式版本和 Steam 账号"));
    }
    if input.match_id.is_empty()
        || input.match_id.len() > 96
        || !input
            .match_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(invalid(
            "战绩编号只能使用字母、数字、短横线和下划线，最多 96 位",
        ));
    }
    validate(&mut input.result, input.finished_unix_ms)?;
    let match_id = format!("file-{}", input.match_id);
    if let Some(old) = archive.records.iter().find(|r| r.match_id == match_id) {
        if old.source != MatchSource::Corrected
            && (old.finished_unix_ms != input.finished_unix_ms || old.result != input.result)
        {
            return Err(invalid("同一战绩编号已存在不同内容，已保留原记录"));
        }
        return Ok(None);
    }
    archive.records.push(MatchRecord {
        match_id: match_id.clone(),
        finished_unix_ms: input.finished_unix_ms,
        source: MatchSource::File,
        result: input.result,
    });
    Ok(Some((input.finished_unix_ms, match_id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test_support::{host, steam_host, temp_root, watched_host};
    use nightferry_contract::MatchPlayer;
    use std::sync::{Arc, Mutex, atomic::Ordering};

    const A: &str = "76561198000000000";
    const B: &str = "76561198000000001";

    fn result() -> MatchResult {
        MatchResult {
            nightlord: " 三头犬 ".into(),
            outcome: MatchOutcome::Victory,
            duration_seconds: Some(1200),
            players: [
                ("我", Some(300)),
                ("伙伴", Some(200)),
                ("另一位", Some(100)),
            ]
            .into_iter()
            .map(|(name, damage)| MatchPlayer {
                name: name.into(),
                nightfarer: None,
                damage,
                damage_taken: None,
            })
            .collect(),
        }
    }

    fn request() -> SaveMatchRequest {
        SaveMatchRequest {
            match_id: None,
            finished_unix_ms: Some(1700000000000),
            result: result(),
        }
    }

    fn history(host: &Host, id: &str) -> MatchHistory {
        host.match_history(&MatchHistoryRequest {
            steam_id: id.into(),
        })
        .unwrap()
    }

    fn export(id: &str) -> Vec<u8> {
        serde_json::to_vec(&MatchFile {
            schema_version: 1,
            steam_id: A.into(),
            match_id: id.into(),
            finished_unix_ms: 1700000000000,
            result: result(),
        })
        .unwrap()
    }

    #[test]
    fn history_survives_restart_and_separates_accounts_and_unknown_damage() {
        let root = temp_root("match-history");
        let login = Arc::new(Mutex::new(Some(A.into())));
        let mut host = steam_host(root.clone(), login.clone());
        let win = host.save_match(A, &request()).unwrap();
        assert_eq!(win.matches[0].team_damage, Some(600));
        assert_eq!(
            win.matches[0].shares_permille,
            [Some(500), Some(333), Some(167)]
        );
        assert_eq!(win.matches[0].record.result.nightlord, "三头犬");
        let mut another = request();
        another.finished_unix_ms = Some(1700000001000);
        another.result.outcome = MatchOutcome::Defeat;
        another.result.players[0].damage = None;
        host.save_match(A, &another).unwrap();
        another.result.outcome = MatchOutcome::Abandoned;
        another.result.players[0].damage = Some(0);
        another.finished_unix_ms = Some(1700000002000);
        host.save_match(A, &another).unwrap();
        drop(host);

        let mut host = steam_host(root.clone(), login.clone());
        let h = history(&host, A);
        assert_eq!(h.matches.len(), 3);
        assert_eq!(h.matches[0].record.result.outcome, MatchOutcome::Abandoned);
        assert_eq!(h.matches[1].team_damage, None);
        assert_eq!(h.matches[1].recorded_damage, 300);
        assert_eq!(
            h.stats,
            MatchStats {
                victories: 1,
                defeats: 1,
                abandoned: 1,
                recorded_matches: 2,
                personal_damage: 300,
                best_damage: Some(300),
                ..MatchStats::default()
            }
        );
        fs::create_dir_all(root.join("appdata/Nightreign").join(B)).unwrap();
        *login.lock().unwrap() = Some(B.into());
        assert!(host.save_match(A, &request()).is_err());
        host.snapshot();
        assert!(history(&host, B).matches.is_empty());
        assert!(host.save_match(A, &request()).is_err());
        assert!(host.save_match("../", &request()).is_err());
        assert!(
            host.delete_match(
                B,
                &DeleteMatchRequest {
                    match_id: win.saved_id.unwrap()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn damage_taken_uses_its_own_denominator_and_preserves_legacy_files() {
        let mut host = host("match-taken");
        let legacy = host.save_match(A, &request()).unwrap();
        assert_eq!(legacy.matches[0].team_damage_taken, None);
        assert_eq!(legacy.stats.recorded_taken_matches, 0);
        let path = host.match_root(A).unwrap().join("history.json");
        assert!(!fs::read_to_string(&path).unwrap().contains("damageTaken"));
        let mut full = request();
        for (p, amount) in full.result.players.iter_mut().zip([1200, 600, 200]) {
            p.damage_taken = Some(amount);
        }
        full.result.players[2].damage = None;
        let added = host.save_match(A, &full).unwrap();
        assert_eq!(added.matches[0].team_damage, None);
        assert_eq!(added.matches[0].team_damage_taken, Some(2000));
        assert_eq!(
            added.matches[0].taken_shares_permille,
            [Some(600), Some(300), Some(100)]
        );
        assert_eq!(added.stats.personal_damage_taken, 1200);
        assert_eq!(added.stats.recorded_taken_matches, 1);
        assert_eq!(added.stats.best_damage_taken, Some(1200));
        let mut partial = request();
        partial.result.players[0].damage_taken = Some(0);
        partial.result.players[1].damage_taken = Some(10);
        let added = host.save_match(A, &partial).unwrap();
        assert_eq!(added.stats.recorded_taken_matches, 2);
        assert_eq!(added.matches[0].team_damage, Some(600));
        assert_eq!(added.matches[0].recorded_damage_taken, 10);
        assert_eq!(added.matches[0].team_damage_taken, None);
        assert_eq!(added.matches[0].taken_shares_permille, [None; 3]);
        let reopened = history(&host, A);
        assert_eq!(reopened.stats.recorded_matches, 3);
        assert_eq!(reopened.stats.personal_damage_taken, 1200);
        assert_eq!(
            reopened.matches[1].record.result.players[2].damage_taken,
            Some(200)
        );
    }

    #[test]
    fn changes_and_deletions_recompute_totals_without_appending() {
        let mut host = host("match-edit");
        let h = host.save_match(A, &request()).unwrap();
        let mut edit = request();
        edit.match_id = h.saved_id;
        edit.finished_unix_ms = None;
        edit.result.outcome = MatchOutcome::Defeat;
        edit.result.players.truncate(1);
        edit.result.players[0].damage = Some(999);
        let updated = host.save_match(A, &edit).unwrap();
        assert_eq!(updated.matches.len(), 1);
        assert_eq!(updated.stats.victories, 0);
        assert_eq!(updated.stats.personal_damage, 999);
        assert_eq!(updated.matches[0].record.finished_unix_ms, 1700000000000);
        let delete = DeleteMatchRequest {
            match_id: updated.saved_id.unwrap(),
        };
        assert_eq!(
            host.delete_match(A, &delete).unwrap().stats,
            MatchStats::default()
        );
        assert!(host.delete_match(A, &delete).is_err());
        assert!(host.save_match(A, &edit).is_err());
    }

    #[test]
    fn invalid_input_and_damaged_history_are_never_silently_replaced() {
        let mut host = host("match-bad-data");
        let mut bad = request();
        bad.result.players.clear();
        assert!(host.save_match(A, &bad).is_err());
        let mut bad = request();
        bad.result.players = vec![bad.result.players[0].clone(); 7];
        assert!(host.save_match(A, &bad).is_err());
        bad.result.players.truncate(3);
        bad.result.duration_seconds = Some(0);
        assert!(host.save_match(A, &bad).is_err());
        bad.result.duration_seconds = None;
        bad.result.nightlord = "  ".into();
        assert!(host.save_match(A, &bad).is_err());
        let path = host.match_root(A).unwrap().join("history.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{oops").unwrap();
        assert_eq!(
            host.save_match(A, &request()).unwrap_err().code,
            "match-history-invalid"
        );
        assert_eq!(fs::read(path).unwrap(), b"{oops");
    }

    #[test]
    fn inbox_accepts_multiple_rounds_and_deduplicates_when_reread() {
        let (mut host, _, events) = watched_host("match-inbox");
        let inbox = PathBuf::from(history(&host, A).inbox_dir);
        fs::write(inbox.join("one.json"), export("one")).unwrap();
        fs::write(inbox.join("two.json"), export("two")).unwrap();
        fs::write(inbox.join("writing.tmp"), b"{").unwrap();
        host.poll_matches();
        assert_eq!(history(&host, A).matches.len(), 2);
        assert!(inbox.join("one.json.done").exists());
        assert!(matches!(
            events.lock().unwrap().as_slice(),
            [AppEvent::Settlement {
                match_id: Some(_),
                ..
            }]
        ));
        fs::write(inbox.join("repeat.json"), export("one")).unwrap();
        host.poll_matches();
        assert_eq!(history(&host, A).matches.len(), 2);
        assert_eq!(events.lock().unwrap().len(), 1);
        let mut edit = request();
        edit.match_id = Some("file-one".into());
        let h = host.save_match(A, &edit).unwrap();
        assert_eq!(
            h.matches
                .iter()
                .find(|r| r.record.match_id == "file-one")
                .unwrap()
                .record
                .source,
            MatchSource::Corrected
        );
        let mut wrong: MatchFile = serde_json::from_slice(&export("elsewhere")).unwrap();
        wrong.steam_id = B.into();
        fs::write(
            inbox.join("wrong.json"),
            serde_json::to_vec(&wrong).unwrap(),
        )
        .unwrap();
        fs::write(inbox.join("oversize.json"), vec![b' '; 33000]).unwrap();
        fs::write(inbox.join("bad.json"), b"{}").unwrap();
        host.poll_matches();
        host.poll_matches();
        assert_eq!(history(&host, A).matches.len(), 2);
        assert_eq!(events.lock().unwrap().len(), 2);
        assert!(inbox.join("wrong.json").exists());
        assert!(inbox.join("bad.json").exists());
    }

    #[test]
    fn exit_only_prompts_after_observed_game_and_does_not_create_a_match() {
        let (mut host, running, events) = watched_host("match-prompt");
        host.watch_match_session();
        host.poll_matches();
        assert!(events.lock().unwrap().is_empty());
        running.store(true, Ordering::SeqCst);
        host.poll_matches();
        running.store(false, Ordering::SeqCst);
        host.poll_matches();
        assert!(
            matches!(events.lock().unwrap().as_slice(), [AppEvent::StateChanged { reason }] if reason == "game-started")
        );
        host.poll_matches();
        host.poll_matches();
        assert!(matches!(
            events.lock().unwrap().as_slice(),
            [AppEvent::StateChanged { .. }, AppEvent::StateChanged { reason }, AppEvent::Settlement { match_id: None, .. }]
            if reason == "game-stopped"
        ));
        assert!(history(&host, A).matches.is_empty());
        host.watch_match_session();
        running.store(true, Ordering::SeqCst);
        host.poll_matches();
        host.save_match(A, &request()).unwrap();
        running.store(false, Ordering::SeqCst);
        host.poll_matches();
        host.poll_matches();
        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| matches!(event, AppEvent::Settlement { .. }))
                .count(),
            1
        );
    }
}
