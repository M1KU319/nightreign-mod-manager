//! 首页只展示当前账号最近的结算，占比由宿主统一计算。
use leptos::prelude::*;
use nightferry_contract::{MatchHistory, MatchReport, Snapshot};

use super::{charts::sectors, duration, number, outcome};
use super::super::{account_id, navigation::icon, Page, Settlement};

#[component]
pub(in crate::view) fn Recent(
    snapshot: RwSignal<Option<Snapshot>>,
    history: RwSignal<Option<MatchHistory>>,
    settlement: Settlement,
    page: Page,
) -> impl IntoView {
    let taken = RwSignal::new(false);
    let account = Memo::new(move |_| account_id(snapshot));
    let latest = Memo::new(move |_| {
        let id = account.get()?;
        history.with(|h| h.as_ref().filter(|h| h.steam_id == id)?.matches.first().cloned())
    });
    let open = Callback::new(move |()| {
        if let Some(id) = account.get_untracked() {
            let match_id = latest.with_untracked(|report| report.as_ref().map(|r| r.record.match_id.clone()));
            if match_id.is_some() {
                settlement.set(Some((id, match_id)));
            } else {
                page.set("matches");
            }
        } else {
            page.set("saves");
        }
    });

    view! {
        <section class="panel last-panel" id="recent-match">
            <header>
                <h2>"最近一局"</h2>
                <button class="text-button" on:click=move |_| {
                    if latest.with_untracked(Option::is_some) { open.run(()); } else { page.set("matches"); }
                }>{move || if latest.with(Option::is_some) { "查看结算" } else { "全部战绩" }}{icon("right",15)}</button>
            </header>
            {move || match latest.get() {
                None => view! {
                    <div class="empty-state">
                        {icon("trophy",34)}<p>{if account.get().is_some() { "还没有战绩" } else { "请先确认 Steam 账号" }}</p>
                        <button class="btn outline" on:click=move |_| open.run(())>
                            {if account.get().is_some() { "查看自动统计" } else { "查看存档" }}
                        </button>
                    </div>
                }.into_any(),
                Some(report) => {
                    let result = &report.record.result;
                    let (_, label, tone) = outcome(result.outcome);
                    let tone = match tone { "ok" => "green", "bad" => "red", _ => "quiet" };
                    let nightlord = result.nightlord.clone();
                    let time = result.duration_seconds.map(duration);
                    view! {
                        <div class="recent-body">
                            <div class="recent-meta">
                                <span class=format!("result {tone}")>{label}</span>
                                <b>{nightlord}</b>
                                {time.map(|time| view! { <span class="duration">{icon("clock",14)}{time}</span> })}
                                <div class="segments" style="--choices:2" role="group" aria-label="本局指标">
                                    <button aria-pressed=move || (!taken.get()).to_string() on:click=move |_| taken.set(false)>"输出"</button>
                                    <button aria-pressed=move || taken.get().to_string() on:click=move |_| taken.set(true)>"承伤"</button>
                                    <span class="selection" aria-hidden="true" class:taken=move || taken.get()>
                                        <span>"输出"</span><span>"承伤"</span>
                                    </span>
                                </div>
                            </div>
                            {move || donut(&report, taken.get(), open)}
                        </div>
                    }.into_any()
                }
            }}
        </section>
    }
}

fn donut(report: &MatchReport, taken: bool, open: Callback<()>) -> impl IntoView + use<> {
    let (total, shares, label) = if taken {
        (report.team_damage_taken, &report.taken_shares_permille, "全队承伤")
    } else {
        (report.team_damage, &report.shares_permille, "全队输出")
    };
    let players = &report.record.result.players;
    let values = shares.iter().map(|value| u32::from(value.unwrap_or_default())).enumerate();
    let slices = sectors(values,1000).map(|(index,path)| view! {
        <path data-player=index d=path></path>
    }).collect_view();
    let sum = total.map(number).unwrap_or_else(|| "数据不全".into());
    view! {
        <div class="donut-and-list" class:many={players.len() > 3}>
            <button class="donut-link" aria-label="打开本局结算" on:click=move |_| open.run(())>
                <span class="ring" class:empty=total.unwrap_or_default()==0>
                    <svg viewBox="0 0 120 120" aria-hidden="true" fill="none" stroke-width="13">
                        <circle cx="60" cy="60" r="49" stroke="#2a3544"></circle>
                        {slices}
                    </svg>
                    <span class="ring-text" class:compact={sum.len() > 9}><strong>{sum.clone()}</strong><span>{label}</span></span>
                </span>
            </button>
            <div class="legend">
                {players.iter().enumerate().map(|(index,p)| {
                    let value = if taken { p.damage_taken } else { p.damage };
                    let pct = shares.get(index).copied().flatten().map(|v| {
                        if v % 10 == 0 { format!("{}%",v/10) } else { super::charts::percentage(v) }
                    }).unwrap_or_else(|| "–".into());
                    view! {
                        <button data-player=index on:click=move |_| open.run(())>
                            <span class="member-key"></span>
                            <span title=p.name.clone()>{p.name.clone()}</span>
                            <b>{value.map(|v| number(u64::from(v))).unwrap_or_else(|| "未记录".into())}</b>
                            <span>{pct}</span>
                        </button>
                    }
                }).collect_view()}
            </div>
        </div>
    }
}
