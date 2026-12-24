use leptos::{html, prelude::*, task::spawn_local};
use nightferry_contract::{
    AccountRequest, MatchHistory, MatchOutcome, MatchPlayer, MatchRecord, MatchResult,
    SaveMatchRequest,
};

use super::{command, duration, local_time, outcome, player_label};

fn parse_time(value: &str) -> Result<Option<u32>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    let invalid = "请输入分和秒，例如 32:40";
    let (min, sec) = value.split_once(':').ok_or(invalid)?;
    let min = min.parse::<u32>().map_err(|_| invalid)?;
    let sec = sec.parse::<u32>().map_err(|_| invalid)?;
    if sec >= 60 || min > 1440 || !(1..=86400).contains(&(min * 60 + sec)) {
        return Err("对局时长应在 1 秒到 24 小时之间".into());
    }
    Ok(Some(min * 60 + sec))
}

fn text(node: NodeRef<html::Input>) -> String {
    node.get_untracked()
        .map(|el| el.value().trim().to_owned())
        .unwrap_or_default()
}

fn amount_value(
    field: NodeRef<html::Input>,
    index: usize,
    label: &str,
) -> Result<Option<u32>, String> {
    let raw = text(field);
    if raw.is_empty() {
        return Ok(None);
    }
    raw.parse::<u32>()
        .map(Some)
        .map_err(|_| format!("{}的{label}须填非负整数，未知请留空", player_label(index)))
}

#[component]
pub(super) fn ResultForm(
    initial: Option<MatchRecord>,
    steam_id: String,
    on_saved: Callback<MatchHistory>,
    on_close: Callback<()>,
    busy: RwSignal<bool>,
) -> impl IntoView {
    let target = NodeRef::<html::Input>::new();
    let outcome_select = NodeRef::<html::Select>::new();
    let elapsed = NodeRef::<html::Input>::new();
    let finished = NodeRef::<html::Input>::new();
    let members: [[NodeRef<html::Input>; 4]; 6] =
        std::array::from_fn(|_| std::array::from_fn(|_| NodeRef::new()));
    let result = initial.as_ref().map(|r| &r.result);
    let count = RwSignal::new(result.map_or(3, |r| r.players.len()));
    let current = result.map(|r| outcome(r.outcome).0).unwrap_or("");
    let nightlord = result.map(|r| r.nightlord.clone()).unwrap_or_default();
    let time = result
        .and_then(|r| r.duration_seconds)
        .map(duration)
        .unwrap_or_default();
    let date = initial
        .as_ref()
        .map(|r| local_time(r.finished_unix_ms))
        .unwrap_or_default();
    let editing = initial.as_ref().map(|r| r.match_id.clone());
    let title = if editing.is_some() {
        "修改战绩"
    } else {
        "记录本局结算"
    };
    let error = RwSignal::new(None::<String>);

    let collect = move || -> Result<SaveMatchRequest, String> {
        let nightlord = text(target);
        if nightlord.is_empty() {
            return Err("请填写本局夜王或目标".into());
        }
        let outcome = match outcome_select.get_untracked().map(|s| s.value()).as_deref() {
            Some("victory") => MatchOutcome::Victory,
            Some("defeat") => MatchOutcome::Defeat,
            Some("abandoned") => MatchOutcome::Abandoned,
            _ => return Err("请选择本局结果".into()),
        };
        let duration_seconds = parse_time(&text(elapsed))?;
        let when = text(finished);
        let finished_unix_ms = if when.is_empty() {
            None
        } else {
            let ms = js_sys::Date::parse(&when);
            if !ms.is_finite() {
                return Err("请检查结算时间".into());
            }
            Some(ms as i64)
        };
        let mut players = Vec::new();
        for (i, &[name, hero, amount, taken]) in
            members.iter().take(count.get_untracked()).enumerate()
        {
            let name = text(name);
            let nightfarer = text(hero);
            let damage = amount_value(amount, i, "输出伤害")?;
            let damage_taken = amount_value(taken, i, "承伤")?;
            players.push(MatchPlayer {
                name: if name.is_empty() {
                    player_label(i)
                } else {
                    name
                },
                nightfarer: (!nightfarer.is_empty()).then_some(nightfarer),
                damage,
                damage_taken,
            });
        }
        Ok(SaveMatchRequest {
            match_id: editing.clone(),
            finished_unix_ms,
            result: MatchResult {
                nightlord,
                outcome,
                duration_seconds,
                players,
            },
        })
    };

    let submit = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let action = match collect() {
            Ok(action) => action,
            Err(e) => {
                error.set(Some(e));
                return;
            }
        };
        let request = AccountRequest {
            steam_id: steam_id.clone(),
            action,
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let result = command("save_match", &request).await;
            busy.set(false);
            match result {
                Ok(value) => on_saved.run(value),
                Err(e) => {
                    error.try_set(Some(e));
                }
            }
        });
    };

    view! {
        <form id="match-form" on:submit=submit>
            <div>
                <h2 id="match-title">{title}</h2>
                <p class="dialog-note">"按整局填写输出和承伤。未知的数值请留空，确实没有则填 0。"</p>
            </div>
            <div class="match-fields">
                <label class="field"><span>"夜王或目标"</span>
                    <input id="match-nightlord" type="text" maxlength="48" node_ref=target
                        prop:value=nightlord placeholder="输入本局目标" autocomplete="off" />
                </label>
                <label class="field"><span>"结果"</span>
                    <select id="match-outcome" node_ref=outcome_select>
                        <option value="" selected=current.is_empty()>"请选择"</option>
                        <option value="victory" selected=current == "victory">"胜利"</option>
                        <option value="defeat" selected=current == "defeat">"失败"</option>
                        <option value="abandoned" selected=current == "abandoned">"中途退出"</option>
                    </select>
                </label>
                <label class="field"><span>"结算时间 · 留空为现在"</span>
                    <input id="match-finished" type="datetime-local" step="1" node_ref=finished prop:value=date />
                </label>
                <label class="field"><span>"时长 · 分:秒"</span>
                    <input id="match-duration" type="text" node_ref=elapsed prop:value=time placeholder="32:40" />
                </label>
            </div>
            <div class="matches-tools">
                <b>"本局队伍"</b>
                <select id="match-count" aria-label="队伍人数" on:change=move |ev| {
                    if let Ok(n @ 1..=6) = event_target_value(&ev).parse::<usize>() { count.set(n); }
                }>
                    {(1..=6).map(|n| view! {
                        <option value=n.to_string() selected=n == count.get_untracked()>{format!("{n} 人")}</option>
                    }).collect_view()}
                </select>
            </div>
            <div class="member-inputs">
                <div class="member-head" aria-hidden="true">
                    <span>"位置"</span><span>"名字"</span><span>"角色"</span><span>"输出伤害"</span><span>"承伤"</span>
                </div>
                {members.into_iter().enumerate().map(|(i, [name, hero, amount, taken])| {
                    let player = result.and_then(|r| r.players.get(i));
                    let role = player_label(i);
                    let nickname = player.map(|p| p.name.clone()).unwrap_or_default();
                    let character = player.and_then(|p| p.nightfarer.clone()).unwrap_or_default();
                    let damage = player.and_then(|p| p.damage).map(|d| d.to_string()).unwrap_or_default();
                    let received = player.and_then(|p| p.damage_taken).map(|d| d.to_string()).unwrap_or_default();
                    view! {
                        <div class="member-input" hidden=move || { i >= count.get() }>
                            <b>{role.clone()}</b>
                            <input type="text" node_ref=name maxlength="48" id=format!("match-name-{i}")
                                aria-label=format!("{role}名字") prop:value=nickname placeholder="名字" />
                            <input type="text" node_ref=hero maxlength="48" id=format!("match-hero-{i}")
                                aria-label=format!("{role}角色") prop:value=character placeholder="角色" />
                            <input type="text" node_ref=amount inputmode="numeric" maxlength="10" id=format!("match-damage-{i}")
                                aria-label=format!("{role}输出伤害") prop:value=damage placeholder="输出" />
                            <input type="text" node_ref=taken inputmode="numeric" maxlength="10" id=format!("match-taken-{i}")
                                aria-label=format!("{role}承伤") prop:value=received placeholder="承伤" />
                        </div>
                    }
                }).collect_view()}
            </div>
            {move || error.get().map(|text| view! { <p role="alert" class="notice" data-tone="bad">{text}</p> })}
            <div class="dialog-actions">
                <button type="button" class="ts-button quiet" disabled=move || busy.get()
                    on:click=move |_| on_close.run(())>"取消"</button>
                <button class="ts-button" type="submit" id="match-save" disabled=move || busy.get()>
                    {move || if busy.get() { "正在保存…" } else { "保存并查看结算" }}
                </button>
            </div>
        </form>
    }
}
