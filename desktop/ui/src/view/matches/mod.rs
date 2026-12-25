//! 本地战绩页。切换 Steam 账号时关闭旧面板，异步返回的数据也要核对账号。
mod charts;
mod meter;
mod recent;
pub(super) use recent::Recent;
mod form;
mod report;

use leptos::{html, prelude::*, task::spawn_local};
use nightferry_contract::{
    AccountRequest, DeleteMatchRequest, MatchHistory, MatchHistoryRequest, MatchOutcome,
    MatchRecord, MatchReport, MatchStats, Snapshot,
};
use wasm_bindgen::JsValue;

use super::{CopyPath, account_id, target_value};
use crate::ipc::{invoke, object};
use form::ResultForm;
use report::ResultPanel;

#[derive(Clone)]
enum Panel {
    Edit(Option<MatchRecord>),
    View(MatchReport),
    Delete(MatchReport),
}

async fn command<T: serde::Serialize>(name: &str, request: &T) -> Result<MatchHistory, String> {
    let json = serde_json::to_string(request).map_err(|e| e.to_string())?;
    let request = js_sys::JSON::parse(&json).map_err(|_| "无法生成战绩请求".to_owned())?;
    invoke(name, object(&[("request", request)])).await
}

fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut formatted = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            formatted.push(',');
        }
        formatted.push(digit);
    }
    formatted
}

fn damage(n: Option<u32>) -> String {
    n.map(|v| number(u64::from(v)))
        .unwrap_or_else(|| "未记录".into())
}

fn player_label(i: usize) -> String {
    if i == 0 {
        "自己".into()
    } else {
        format!("队友 {i}")
    }
}

fn outcome(outcome: MatchOutcome) -> (&'static str, &'static str, &'static str) {
    match outcome {
        MatchOutcome::Victory => ("victory", "胜利", "ok"),
        MatchOutcome::Defeat => ("defeat", "失败", "bad"),
        MatchOutcome::Abandoned => ("abandoned", "中途退出", "warn"),
    }
}

fn duration(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn local_time(ms: i64) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(ms as f64));
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        date.get_full_year(),
        date.get_month() + 1,
        date.get_date(),
        date.get_hours(),
        date.get_minutes(),
        date.get_seconds()
    )
}

fn date_label(ms: i64) -> String {
    let time = local_time(ms);
    time.chars().take(16).collect::<String>().replace('T', " ")
}

#[component]
pub(super) fn Matches(
    snapshot: RwSignal<Option<Snapshot>>,
    selected: RwSignal<Option<String>>,
    page: RwSignal<&'static str>,
    message: RwSignal<Option<String>>,
    settlement: super::Settlement,
    history: RwSignal<Option<MatchHistory>>,
) -> impl IntoView {
    let account = Memo::new(move |_| account_id(snapshot));
    let panel = RwSignal::new(None::<Panel>);
    let error = RwSignal::new(None::<String>);
    let dialog = NodeRef::<html::Dialog>::new();
    let busy = RwSignal::new(false);
    let query = RwSignal::new(String::new());
    let filter = RwSignal::new(String::new());
    let limit = RwSignal::new(20usize);
    let generation = RwSignal::new(0u64);
    // 统计模组可能在结算后立即补写队员数据。刷新时保留尚未显示的结算编号。
    let pending = RwSignal::new(None::<String>);
    let close = Callback::new(move |()| {
        panel.set(None);
        if let Some(dialog) = dialog.get()
            && dialog.open()
        {
            dialog.close();
        }
    });
    let open = Callback::new(move |next: Panel| {
        panel.set(Some(next));
        if let Some(dialog) = dialog.get() {
            if !dialog.open() {
                let _ = dialog.show_modal();
            }
            dialog.set_scroll_top(0);
        }
    });

    let load = move |show: Option<String>| {
        let Some(steam_id) = account.get_untracked() else {
            return;
        };
        let token = generation.get_untracked() + 1;
        if show.is_some() {
            pending.set(show);
        }
        generation.set(token);
        error.set(None);
        spawn_local(async move {
            let request = MatchHistoryRequest {
                steam_id: steam_id.clone(),
            };
            let result = command("match_history", &request).await;
            if account.get_untracked().as_ref() != Some(&steam_id)
                || generation.get_untracked() != token
            {
                return;
            }
            match result {
                Ok(value) => {
                    if let Some(id) = pending.get_untracked()
                        && let Some(report) = value.matches.iter().find(|r| r.record.match_id == id)
                    {
                        pending.set(None);
                        // 新结算不能覆盖未提交的录入表或删除确认。
                        if panel.with_untracked(|p| {
                            matches!(p, Some(Panel::Edit(_) | Panel::Delete(_)))
                        }) {
                            message
                                .set(Some("新结算已保存，完成当前操作后可在战绩中查看。".into()));
                        } else {
                            page.set("matches");
                            open.run(Panel::View(report.clone()));
                        }
                    } else if let Some(Panel::View(old)) = panel.get_untracked()
                        && let Some(updated) = value.matches.iter().find(|r| r.record.match_id == old.record.match_id)
                        && updated != &old
                    {
                        panel.set(Some(Panel::View(updated.clone())));
                    }
                    history.set(Some(value));
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    Effect::new(move |_| {
        let _ = account.get();
        close.run(());
        pending.set(None);
        history.set(None);
        busy.set(false);
        error.set(None);
        query.set(String::new());
        filter.set(String::new());
        limit.set(20);
        load(None);
    });

    Effect::new(move |_| {
        let Some((id, incoming)) = settlement.get() else {
            return;
        };
        if account.get_untracked().as_ref() != Some(&id) {
            return;
        }
        load(incoming);
    });

    let saved = Callback::new(move |value: MatchHistory| {
        if account.get_untracked().as_ref() != Some(&value.steam_id) {
            return;
        }
        generation.update(|v| *v += 1);
        if let Some(report) = value
            .matches
            .iter()
            .find(|r| value.saved_id.as_ref() == Some(&r.record.match_id))
        {
            open.run(Panel::View(report.clone()));
        } else {
            close.run(());
        }
        history.set(Some(value));
        error.set(None);
    });

    let delete = Callback::new(move |match_id: String| {
        if busy.get_untracked() {
            return;
        }
        let Some(steam_id) = account.get_untracked() else {
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let request = AccountRequest {
                steam_id: steam_id.clone(),
                action: DeleteMatchRequest { match_id },
            };
            let result = command("delete_match", &request).await;
            if account.get_untracked().as_ref() == Some(&steam_id) {
                busy.set(false);
                match result {
                    Ok(value) => saved.run(value),
                    Err(e) => {
                        close.run(());
                        error.set(Some(e));
                    }
                }
            }
        });
    });

    view! {
        <div class="page-head">
            <div>
                <h1>"战绩"</h1>
                <p>{move || account.get().map(|id| format!("SteamID64  {id} · 仅保存在本机"))
                    .unwrap_or_else(|| "在「存档」确认 Steam 账号后即可记战绩。".into())}</p>
            </div>
            <div class="tools">
                <button class="ts-button quiet" id="matches-refresh" disabled=move || account.get().is_none()
                    on:click=move |_| load(None)>"刷新"</button>
                <button class="ts-button quiet" id="matches-add" disabled=move || history.with(Option::is_none)
                    on:click=move |_| open.run(Panel::Edit(None))>"手动补录"</button>
            </div>
        </div>
        <meter::Meter snapshot=snapshot selected=selected page=page message=message />
        {move || error.get().map(|text| view! { <p class="notice" data-tone="bad" role="alert">{text}</p> })}
        {move || history.with(|value| value.as_ref().map(|h| view! {
            <Overview stats=h.stats.clone() />
        }))}
        <section class="panel match-history" hidden=move || history.with(Option::is_none)>
            <div class="matches-tools">
                <h2>"历史战绩"</h2>
                <input id="matches-search" type="search" placeholder="搜索夜王、角色或队员" aria-label="搜索战绩"
                    prop:value=move || query.get()
                    on:input=move |ev| { query.set(event_target_value(&ev)); limit.set(20); } />
                <select id="matches-outcome" aria-label="筛选对局结果" prop:value=move || filter.get()
                    on:change=move |ev| { filter.set(target_value(&ev)); limit.set(20); }>
                    <option value="">"全部结果"</option>
                    <option value="victory">"胜利"</option>
                    <option value="defeat">"失败"</option>
                    <option value="abandoned">"中途退出"</option>
                </select>
            </div>
            {move || {
                let keyword = query.get().trim().to_lowercase();
                let kind = filter.get();
                let count = limit.get();
                history.with(|value| value.as_ref().map(|h| {
                    let rows: Vec<_> = h.matches.iter().filter(|r| {
                        let result = &r.record.result;
                        (kind.is_empty() || outcome(result.outcome).0 == kind) &&
                            (keyword.is_empty() || result.nightlord.to_lowercase().contains(&keyword) ||
                            result.players.iter().any(|p| p.name.to_lowercase().contains(&keyword) ||
                                p.nightfarer.as_ref().is_some_and(|n| n.to_lowercase().contains(&keyword))))
                    }).take(count + 1).collect();
                    let more = rows.len() > count;
                    let empty = if h.matches.is_empty() { "还没有战绩。开启自动统计后，首局结算会出现在这里。" }
                        else { "没有符合当前筛选条件的战绩。" };
                    view! {
                        {rows.is_empty().then(|| view! { <p class="hint">{empty}</p> })}
                        <ul class="match-list">
                            {rows.into_iter().take(count).map(|r| {
                                let report = r.clone();
                                let result = &r.record.result;
                                let (_, label, tone) = outcome(result.outcome);
                                let when = date_label(r.record.finished_unix_ms);
                                let elapsed = result.duration_seconds.map(duration).unwrap_or_else(|| "时长未知".into());
                                let me = damage(result.players.first().and_then(|p| p.damage));
                                let taken = damage(result.players.first().and_then(|p| p.damage_taken));
                                let party = result.players.iter().map(|p| p.nightfarer.as_ref().unwrap_or(&p.name).clone())
                                    .collect::<Vec<_>>().join(" · ");
                                view! {
                                    <li>
                                        <button class="match-row" on:click=move |_| open.run(Panel::View(report.clone()))>
                                            <span class="tag" data-tone=tone>{label}</span>
                                            <span class="cell-stack"><b>{result.nightlord.clone()}</b><small>{party}</small></span>
                                            <span class="cell-stack"><span>{when}</span><small>{format!("{} 人 · {elapsed}", result.players.len())}</small></span>
                                            <span class="cell-stack match-personal">
                                                <b>{format!("输出  {me}")}</b><small>{format!("承伤  {taken}")}</small>
                                            </span>
                                            <span class="hint">"查看结算 ›"</span>
                                        </button>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                        {more.then(|| view! { <button class="ts-button quiet small" on:click=move |_| limit.update(|n| *n += 20)>"显示更多"</button> })}
                    }
                }))
            }}
        </section>
        {move || history.with(|value| value.as_ref().map(|h| view! {
            <details class="panel match-help">
                <summary>"接入其他结算工具"</summary>
                <p>"仅供支持 NIGHTFERRY 结算格式的工具使用。使用 DamageMeter 时无需操作。"</p>
                <code class="mono" id="matches-inbox">{h.inbox_dir.clone()}</code>
                <CopyPath path=h.inbox_dir.clone() />
            </details>
        }))}
        <dialog class="settlement" id="match-dialog" aria-labelledby="match-title" node_ref=dialog
            on:cancel=move |event: web_sys::Event| { event.prevent_default(); if !busy.get_untracked() { close.run(()); } }>
            {move || match panel.get() {
                Some(Panel::Edit(record)) => view! {
                    <ResultForm initial=record steam_id=account.get_untracked().unwrap_or_default()
                        on_saved=saved on_close=close busy=busy />
                }.into_any(),
                Some(Panel::View(report)) => view! {
                    <ResultPanel report=report on_close=close
                        on_edit=Callback::new(move |record| open.run(Panel::Edit(Some(record))))
                        on_delete=Callback::new(move |report| open.run(Panel::Delete(report))) />
                }.into_any(),
                Some(Panel::Delete(report)) => {
                    let id = report.record.match_id.clone();
                    let label = format!("{} · {}", report.record.result.nightlord, date_label(report.record.finished_unix_ms));
                    view! {
                        <div class="match-confirm">
                            <h2 id="match-title">"删除这局战绩？"</h2>
                            <p>{label}</p>
                            <p class="dialog-note">"删除后无法撤销。不会改动游戏存档。"</p>
                            <div class="dialog-actions">
                                <button class="ts-button quiet" disabled=move || busy.get()
                                    on:click=move |_| open.run(Panel::View(report.clone()))>"取消"</button>
                                <button class="ts-button" id="match-delete-confirm" disabled=move || busy.get()
                                    on:click=move |_| delete.run(id.clone())>"确认删除"</button>
                            </div>
                        </div>
                    }.into_any()
                }
                None => ().into_any(),
            }}
        </dialog>
    }
}

#[component]
fn Overview(stats: MatchStats) -> impl IntoView {
    let finished = stats.victories + stats.defeats;
    let rate = if finished == 0 {
        "—".into()
    } else {
        format!(
            "{:.1}%",
            f64::from(stats.victories) * 100.0 / f64::from(finished)
        )
    };
    view! {
        <dl id="match-stats" class="match-stats">
            {charts::outcomes(&stats)}
            <div><dt>"胜率"</dt><dd>{rate}</dd><dd>"仅计胜负局"</dd></div>
            {personal_stat("我的累计伤害", stats.personal_damage, stats.recorded_matches, stats.best_damage)}
            {personal_stat("我的累计承伤", stats.personal_damage_taken, stats.recorded_taken_matches, stats.best_damage_taken)}
        </dl>
    }
}

fn personal_stat(label: &'static str, sum: u64, matches: u32, peak: Option<u32>) -> impl IntoView {
    let count = u64::from(matches);
    let total = if count == 0 {
        "—".into()
    } else {
        number(sum)
    };
    let detail = (sum + count / 2)
        .checked_div(count)
        .map(|avg| {
            format!(
                "场均 {} · 最高 {} · {} 局",
                number(avg),
                damage(peak),
                count
            )
        })
        .unwrap_or_else(|| "未记录".into());
    view! { <div><dt>{label}</dt><dd>{total}</dd><dd>{detail}</dd></div> }
}
