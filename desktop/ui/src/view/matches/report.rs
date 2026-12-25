use leptos::prelude::*;
use nightferry_contract::{MatchRecord, MatchReport, MatchSource};

use super::charts::{Selection, breakdown, percentage};
use super::{damage, date_label, duration, number, outcome, player_label};

#[component]
pub(super) fn ResultPanel(
    report: MatchReport,
    on_edit: Callback<MatchRecord>,
    on_delete: Callback<MatchReport>,
    on_close: Callback<()>,
) -> impl IntoView {
    let record = &report.record;
    let result = &record.result;
    let (_, label, tone) = outcome(result.outcome);
    let source = match record.source {
        MatchSource::Manual => "手动记录",
        MatchSource::File => "本地文件",
        MatchSource::DamageMeter => "自动统计 · DamageMeter",
        MatchSource::Corrected => "已修订",
    };
    let time = date_label(record.finished_unix_ms);
    let elapsed = result
        .duration_seconds
        .map(duration)
        .unwrap_or_else(|| "时长未记录".into());
    let edit_record = record.clone();
    let personal = damage(result.players.first().and_then(|p| p.damage));
    let personal_taken = damage(result.players.first().and_then(|p| p.damage_taken));
    let missing = result.players.iter().filter(|p| p.damage.is_none()).count();
    let missing_taken = result
        .players
        .iter()
        .filter(|p| p.damage_taken.is_none())
        .count();
    let total_label = if missing > 0 {
        "已记录伤害"
    } else {
        "全队伤害"
    };
    let taken_label = if missing_taken > 0 {
        "已记录承伤"
    } else {
        "全队承伤"
    };
    let total = aggregate(report.recorded_damage, missing, result.players.len());
    let total_taken = aggregate(
        report.recorded_damage_taken,
        missing_taken,
        result.players.len(),
    );
    let mut notes = Vec::new();
    if missing > 0 {
        notes.push(format!("有 {missing} 人未记录输出，暂不计算输出占比。"));
    } else if report.team_damage == Some(0) {
        notes.push("全队总伤害为 0，本局无伤害占比。".into());
    }
    if missing_taken > 0 {
        notes.push(format!(
            "有 {missing_taken} 人未记录承伤，暂不计算承伤占比。"
        ));
    } else if report.team_damage_taken == Some(0) {
        notes.push("全队承伤为 0，本局无承伤占比。".into());
    }
    if (missing > 0 || missing_taken > 0) && record.source == MatchSource::DamageMeter {
        notes.push("队友也需要开启 DamageMeter，数据同步后会自动更新。".into());
    }
    if notes.is_empty() {
        notes.push("输出和承伤分别按全队总量计算，秒伤按整局时长计算。".into());
    }
    let note = notes.join("");
    let selection = Selection::new();
    let charts = breakdown(&report, selection);
    let large_numbers = [&personal, &total, &personal_taken, &total_taken]
        .iter()
        .any(|s| s.len() > 9);

    view! {
        <div class="match-result" id="match-report">
            <header>
                <div class="matches-tools">
                    <span class="tag" data-tone=tone>{label}</span>
                    <span class="hint">{source}</span>
                </div>
                <h2 id="match-title">{format!("本局结算 · {}", result.nightlord)}</h2>
                <p class="dialog-note">{format!("{time} · {} 人 · {elapsed}", result.players.len())}</p>
            </header>
            <div class="damage-summary" class:large-numbers=large_numbers>
                <div><span>"我的伤害"</span><strong>{personal}</strong></div>
                <div><span>{total_label}</span><strong>{total}</strong></div>
                <div><span>"我的承伤"</span><strong>{personal_taken}</strong></div>
                <div><span>{taken_label}</span><strong>{total_taken}</strong></div>
            </div>
            <div class="damage-breakdown">
                {charts}
                <ol class="damage-list" aria-label="选择队员查看输出及承伤占比">
                    {result.players.iter().enumerate().map(|(i, player)| {
                        let output_share = report.shares_permille.get(i).copied().flatten();
                        let taken_share = report.taken_shares_permille.get(i).copied().flatten();
                        let dps = player.damage.zip(result.duration_seconds).filter(|(_, t)| *t > 0)
                            .map(|(d, t)| format!("秒伤 {:.1}", f64::from(d) / f64::from(t)))
                            .unwrap_or_else(|| "秒伤 —".into());
                        let who = player_label(i);
                        let role = (player.name != who).then_some(who);
                        let name = player.name.clone();
                        let hero = player.nightfarer.clone().unwrap_or_default();
                        view! {
                            <li>
                                <button type="button" class="damage-row" data-player=i
                                    aria-pressed=move || (selection.selected.get() == i).to_string()
                                    class:active=move || selection.active.get() == i
                                    on:mouseenter=move |_| selection.hovered.set(Some(i))
                                    on:mouseleave=move |_| selection.hovered.set(None)
                                    on:click=move |_| selection.choose(i)>
                                    <span class="damage-info">
                                        <span>
                                            <span class="member-dot" aria-hidden="true"></span>
                                            <b>{name}</b>
                                            <small>{role}</small>
                                            <small>{hero}</small>
                                        </span>
                                        <small>{dps}</small>
                                    </span>
                                    {metric("输出", "damage-share", player.damage, output_share)}
                                    {metric("承伤", "taken-share", player.damage_taken, taken_share)}
                                </button>
                            </li>
                        }
                    }).collect_view()}
                </ol>
            </div>
            <p class="dialog-note">
                {(result.players.len() > 1 && (report.team_damage.unwrap_or(0) > 0 ||
                    report.team_damage_taken.unwrap_or(0) > 0)).then_some("点击队员或圆环切换查看。")}
                {note}
            </p>
            <div class="dialog-actions">
                <button class="ts-button quiet" id="match-delete" on:click=move |_| on_delete.run(report.clone())>"删除"</button>
                <button class="ts-button quiet" id="match-edit" on:click=move |_| on_edit.run(edit_record.clone())>"修改"</button>
                <button class="ts-button" id="match-close" on:click=move |_| on_close.run(())>"完成"</button>
            </div>
        </div>
    }
}

fn aggregate(known: u64, missing: usize, players: usize) -> String {
    if missing == players {
        "未记录".to_owned()
    } else {
        number(known)
    }
}

fn metric(
    label: &'static str,
    class: &'static str,
    value: Option<u32>,
    share: Option<u16>,
) -> impl IntoView {
    let percent = share.map(percentage);
    let text = percent.clone().unwrap_or_else(|| "—".into());
    view! {
        <span class="damage-metric" data-metric=label>
            <span>{label}</span>
            <span class="progress" aria-hidden="true">
                {percent.map(|width| view! { <i style=format!("--value: {width}")></i> })}
            </span>
            <strong>{damage(value)}</strong>
            <span class=class>{text}</span>
        </span>
    }
}
