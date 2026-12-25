//! NightreignDamageMeter.dll 的 Records/run-*.json。
//! 格式依据 aa903061825/NightreignModSource 的 native/DamageMeter/source/DmRecords.h。
//! 只读取整局汇总。fights 是同一批伤害的分场明细，不能再相加。

use nightferry_contract::{MatchOutcome, MatchPlayer, MatchRecord, MatchResult, MatchSource};
use serde::Deserialize;

pub(super) const MAX_BYTES: u64 = 4 * 1024 * 1024;
const SCHEMA: &str = "EldenNR.DamageMeter.Run.v1";
const HEROES: [&str; 10] = [
    "追踪者",
    "守护者",
    "铁之眼",
    "女爵",
    "无赖",
    "复仇者",
    "隐士",
    "执行者",
    "学者",
    "送葬者",
];

// 有意忽略房间号、装备、地图轨迹、点赞等额外字段。它们可能在结算后重新写入。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    schema: String,
    #[serde(default)]
    finished: bool,
    #[serde(default)]
    outcome: String,
    #[serde(default)]
    serial: u32,
    #[serde(default)]
    started_at: i64,
    #[serde(default)]
    duration_ms: u32,
    #[serde(default)]
    bosses: Vec<String>,
    #[serde(default)]
    players: Vec<Row>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Row {
    id: String,
    local: bool,
    name: String,
    hero: Option<i32>,
    synced: Option<bool>,
    damage: Option<u32>,
    taken: Option<u32>,
}

// 有些工具会把账号直接当成昵称。不要将其写入历史、窗口或提示。
fn label(text: &str, limit: usize) -> Option<&str> {
    let text = text.trim();
    if text.is_empty()
        || text.chars().count() > limit
        || text.chars().any(char::is_control)
        || text
            .split(|c: char| !c.is_ascii_digit())
            .any(|s| s.len() >= 17)
    {
        return None;
    }
    Some(text)
}

/// None 表示未结算、尚缺数据或属于其他账号。只在拿到明确结果后占用战绩编号。
pub(super) fn parse(bytes: &[u8], steam_id: &str) -> Result<Option<MatchRecord>, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("伤害统计文件超过 4 MiB".into());
    }
    let mut run: Run = match serde_json::from_slice(bytes) {
        Ok(run) => run,
        Err(e) if e.is_eof() => return Ok(None),
        Err(_) => return Err("伤害统计文件的 JSON 格式或字段值有误".into()),
    };
    if run.schema != SCHEMA {
        return Err("此版本的伤害统计文件暂不支持".into());
    }
    if !run.finished || run.players.is_empty() {
        return Ok(None);
    }
    // 断线也可能写出 finished=true、outcome=unknown。重连后会重写同一局。
    let outcome = match run.outcome.as_str() {
        "victory" => MatchOutcome::Victory,
        "defeat" => MatchOutcome::Defeat,
        "left" => MatchOutcome::Abandoned,
        "" | "unknown" => return Ok(None),
        _ => return Err("无法识别这局的结算结果".into()),
    };
    let Some(local) = run.players.iter().position(|p| p.local) else {
        return Ok(None);
    };
    if run.players[local].id != steam_id || steam_id.is_empty() {
        return Ok(None);
    }
    if run.players.len() > 6 || run.players.iter().filter(|p| p.local).count() != 1 {
        return Err("队员人数或本人标记有误".into());
    }
    if run.started_at <= 0 || run.serial == 0 || !(1..=86_400_000).contains(&run.duration_ms) {
        return Err("对局编号、开始时间或时长有误".into());
    }
    let finished_unix_ms = run
        .started_at
        .checked_mul(1000)
        .and_then(|ms| ms.checked_add(i64::from(run.duration_ms)))
        .ok_or("结算时间超出范围")?;

    // 上游按输出排序。只移动本人，保留队友顺序和中途离队者的贡献。
    run.players[..=local].rotate_right(1);
    let mut players = Vec::with_capacity(run.players.len());
    for (index, row) in run.players.iter().enumerate() {
        if row.id.is_empty() || row.synced.is_none() {
            return Ok(None);
        }
        if row.id.len() != 17
            || !row.id.bytes().all(|b| b.is_ascii_digit())
            || run.players[..index].iter().any(|other| other.id == row.id)
        {
            return Err("队员标识无效或重复".into());
        }
        // synced=false 时上游的零是占位值，不应计入百分比和均值。
        let synced = row.synced == Some(true);
        if (row.local && !synced) || (synced && (row.damage.is_none() || row.taken.is_none())) {
            return Ok(None);
        }
        let name = match label(&row.name, 48) {
            Some(name) => name.to_owned(),
            None if row.local => "自己".into(),
            None => format!("队友 {index}"),
        };
        let nightfarer = row
            .hero
            .and_then(|h| HEROES.get(h as usize))
            .map(|s| (*s).to_owned());
        players.push(MatchPlayer {
            name,
            nightfarer,
            damage: row.damage.filter(|_| synced),
            damage_taken: row.taken.filter(|_| synced),
        });
    }
    // bosses 包含途中遭遇的首领。即使是最后一位也不一定是夜王。
    let nightlord = match run.bosses.last().and_then(|s| label(s, 41)) {
        Some(name) => format!("末场首领 · {name}"),
        None => "出征".to_owned(),
    };
    let mut result = MatchResult {
        nightlord,
        outcome,
        duration_seconds: Some((run.duration_ms / 1000).max(1)),
        players,
    };
    super::validate(&mut result, finished_unix_ms).map_err(|e| e.message)?;
    Ok(Some(MatchRecord {
        match_id: format!("meter-{}-{}", run.started_at, run.serial),
        finished_unix_ms,
        source: MatchSource::DamageMeter,
        result,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const EXAMPLE: &[u8] = include_bytes!("../../../../../desktop/harness/run-example.json");
    const ACCOUNT: &str = "76561198000000000";

    fn fixture() -> Value {
        serde_json::from_slice(EXAMPLE).unwrap()
    }

    fn read(run: &Value) -> Result<Option<MatchRecord>, String> {
        parse(&serde_json::to_vec(run).unwrap(), ACCOUNT)
    }

    #[test]
    fn local_player_is_not_the_top_damage_dealer() {
        let record = parse(EXAMPLE, ACCOUNT).unwrap().unwrap();
        assert_eq!(record.source, MatchSource::DamageMeter);
        assert_eq!(record.match_id, "meter-1772588600-42");
        assert_eq!(record.finished_unix_ms, 1_772_590_400_000);
        let r = record.result;
        assert_eq!(r.nightlord, "末场首领 · 三头犬");
        assert_eq!(r.outcome, MatchOutcome::Victory);
        assert_eq!(r.duration_seconds, Some(1800));
        let rows = r
            .players
            .iter()
            .map(|p| (p.nightfarer.as_deref(), p.damage, p.damage_taken))
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                (Some("追踪者"), Some(24000), Some(2400)),
                (Some("铁之眼"), Some(36000), Some(1500)),
                (Some("守护者"), Some(12000), Some(2100)),
            ]
        );
    }

    #[test]
    fn unconnected_is_unknown_but_connected_zero_is_recorded() {
        let mut run = fixture();
        run["players"][0]["synced"] = json!(false);
        run["players"][0]["hero"] = json!(-1);
        run["players"][2]["inParty"] = json!(false);
        run["players"][2]["damage"] = json!(0);
        let players = read(&run).unwrap().unwrap().result.players;
        assert_eq!(players[1].nightfarer, None);
        assert_eq!(players[1].damage, None);
        assert_eq!(players[1].damage_taken, None);
        assert_eq!(players[2].damage, Some(0));
        assert_eq!(players[2].damage_taken, Some(2100));
    }

    #[test]
    fn ignore_incomplete_foreign_and_provisional_results() {
        assert!(parse(EXAMPLE, "76561198000000001").unwrap().is_none());
        assert!(
            parse(&EXAMPLE[..EXAMPLE.len() / 2], ACCOUNT)
                .unwrap()
                .is_none()
        );
        for (key, value) in [
            ("finished", json!(false)),
            ("outcome", json!("unknown")),
            ("players", json!([])),
        ] {
            let mut run = fixture();
            run[key] = value;
            assert!(read(&run).unwrap().is_none());
        }
        for key in ["local", "id", "synced", "taken", "damage"] {
            let mut run = fixture();
            run["players"][1].as_object_mut().unwrap().remove(key);
            assert!(read(&run).unwrap().is_none());
        }
    }

    #[test]
    fn resumed_and_rewritten_files_keep_the_same_identifier() {
        let mut run = fixture();
        run["bosses"] = json!([]);
        run["outcome"] = json!("defeat");
        let first = read(&run).unwrap().unwrap();
        assert_eq!(first.result.outcome, MatchOutcome::Defeat);
        assert_eq!(first.result.nightlord, "出征");
        run["kudos"] = json!([{"from": ACCOUNT, "to": "76561198000000001"}]);
        run["players"][0]["loadout"] = json!({"route": [[30, 1.2, 7.3]]});
        assert_eq!(read(&run).unwrap().unwrap(), first);
        run["outcome"] = json!("left");
        let left = read(&run).unwrap().unwrap();
        assert_eq!(left.result.outcome, MatchOutcome::Abandoned);
        assert_eq!(left.match_id, first.match_id);
    }

    #[test]
    fn stored_strings_and_errors_omit_player_and_room_ids() {
        let mut run = fixture();
        run["players"][0]["name"] = json!("76561198000000001");
        run["players"][1]["name"] = json!(format!("Steam {ACCOUNT}"));
        run["bosses"] = json!(["109775240000000000"]);
        let stored = serde_json::to_string(&read(&run).unwrap().unwrap()).unwrap();
        for id in [
            "76561198000000001",
            ACCOUNT,
            "76561198000000002",
            "109775240000000000",
        ] {
            assert!(!stored.contains(id));
        }
        run["players"][0]["damage"] = json!(ACCOUNT);
        assert!(!read(&run).unwrap_err().contains(ACCOUNT));
    }

    #[test]
    fn reject_invalid_numbers_version_and_duplicate_rows() {
        for (key, value) in [
            ("schema", json!("EldenNR.DamageMeter.Live.v1")),
            ("outcome", json!("other")),
            ("serial", json!(0)),
            ("startedAt", json!(i64::MAX)),
            ("durationMs", json!(86_400_001)),
        ] {
            let mut run = fixture();
            run[key] = value;
            assert!(read(&run).is_err());
        }
        for (key, value) in [
            ("local", json!(true)),
            ("id", json!(ACCOUNT)),
            ("damage", json!(-1)),
            ("taken", json!(4_294_967_296_u64)),
        ] {
            let mut run = fixture();
            run["players"][2][key] = value;
            assert!(read(&run).is_err());
        }
        let mut run = fixture();
        run["players"] = json!(vec![run["players"][1].clone(); 7]);
        assert!(read(&run).is_err());
        assert!(parse(&vec![b' '; MAX_BYTES as usize + 1], ACCOUNT).is_err());
    }
}
