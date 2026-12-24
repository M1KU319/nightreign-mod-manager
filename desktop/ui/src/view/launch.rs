//! 出发页：选整合包、看就绪程度、启停与排序 Mod、出发。

use leptos::prelude::*;
use nightferry_contract::{
    Environment, Issue, ModKind, ModRow, ModSourceKind, ModState, PackDetail, PackSummary, Readiness, Severity,
    Snapshot,
};

use super::target_checked;

const RING_LENGTH: f64 = 2.0 * std::f64::consts::PI * 52.0;

fn readiness_attr(readiness: Readiness) -> &'static str {
    match readiness {
        Readiness::Ready => "ready",
        Readiness::Attention => "attention",
        Readiness::Blocked => "blocked",
    }
}

fn readiness_text(readiness: Readiness) -> &'static str {
    match readiness {
        Readiness::Ready => "可以出发",
        Readiness::Attention => "可以出发，留意下面几项",
        Readiness::Blocked => "现在不能出发",
    }
}

fn severity_attr(severity: Severity) -> &'static str {
    match severity {
        Severity::Blocker => "blocker",
        Severity::Warning => "warning",
        Severity::Note => "note",
    }
}

fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Blocker => "拦截",
        Severity::Warning => "留意",
        Severity::Note => "备注",
    }
}

fn mod_state_text(state: ModState) -> &'static str {
    match state {
        ModState::Ready => "本地库已有",
        ModState::Missing => "本地库没有",
        ModState::Unverified => "未声明哈希",
    }
}

fn mod_detail(row: &ModRow) -> String {
    let mut parts = vec![
        row.origin.clone(),
        match row.kind {
            ModKind::Native => "native",
            ModKind::Package => "package",
        }
        .to_owned(),
    ];
    if let Some(entry) = &row.entry {
        parts.push(entry.clone());
    }
    if let Some(version) = &row.version {
        parts.push(format!("v{version}"));
    }
    if let Some(sha256) = &row.sha256 {
        parts.push(format!("{}…", sha256.get(..12).unwrap_or(sha256)));
    }
    parts.push(mod_state_text(row.state).to_owned());
    parts.join(" · ")
}

#[component]
fn PackOption(pack: PackSummary, selected: RwSignal<Option<String>>, on_select: Callback<String>) -> impl IntoView {
    let id = pack.id.clone();
    let checked_id = id.clone();
    view! {
        <label>
            <input
                type="radio"
                name="launch-pack"
                value=id.clone()
                prop:checked=move || selected.get().as_deref() == Some(checked_id.as_str())
                on:change=move |_| on_select.run(id.clone())
            />
            {pack.name}
        </label>
    }
}

#[component]
pub(super) fn Launch(
    snapshot: RwSignal<Option<Snapshot>>,
    detail: RwSignal<Option<PackDetail>>,
    selected: RwSignal<Option<String>>,
    on_select: Callback<String>,
    on_toggle: Callback<(u32, bool)>,
    on_move: Callback<(u32, u32)>,
    on_launch: Callback<()>,
) -> impl IntoView {
    let blocked = move || {
        detail
            .get()
            .map(|detail| detail.summary.readiness == Readiness::Blocked)
            .unwrap_or(true)
    };
    let hint = move || {
        let Some(detail) = detail.get() else {
            return if snapshot.with(|s| s.as_ref().is_some_and(|s| s.packs.is_empty())) {
                "还没有整合包。可以先到「存档」确认 Steam 账号，或到「战绩」记录对局。".to_owned()
            } else {
                String::new()
            };
        };
        let summary = detail.summary;
        if summary.readiness == Readiness::Blocked {
            let blocker = summary.issues.iter().find(|issue| issue.severity == Severity::Blocker);
            return match blocker {
                Some(issue) => format!("现在不能出发：{}", issue.message),
                None => "现在不能出发".to_owned(),
            };
        }
        format!(
            "通过 me3 启动，start_online = false · 存档 {}",
            summary.bound_save.unwrap_or_default()
        )
    };

    view! {
        <div class="ts-worktop">
            <h1 class="title">{move || detail.get().map(|detail| detail.summary.name).unwrap_or_default()}</h1>
            <div class="scope">
                <span class="tag" data-tone="mod">"Mod 环境"</span>
                {move || {
                    match detail.get().and_then(|detail| detail.summary.bound_save) {
                        Some(save) => view! { <span class="tag" data-tone="ok">{format!("存档 {save}")}</span> }.into_any(),
                        None => view! { <span class="tag" data-tone="bad">"未绑定存档"</span> }.into_any(),
                    }
                }}
            </div>
            <div class="tools">
                <div class="field">
                    <span>"整合包"</span>
                    <div class="segmented" role="radiogroup" aria-label="整合包">
                        <For
                            each=move || snapshot.get().map(|snapshot| snapshot.packs).unwrap_or_default()
                            key=|pack: &PackSummary| pack.id.clone()
                            let:pack
                        >
                            <PackOption pack=pack selected=selected on_select=on_select />
                        </For>
                    </div>
                </div>
            </div>
            <div class="work">
                {move || detail.get().map(|detail| view! { <Readiness summary=detail.summary /> })}
                <ul class="checks">
                    <For
                        each=move || {
                            detail
                                .get()
                                .map(|detail| detail.summary.issues)
                                .unwrap_or_default()
                        }
                        key=|issue: &Issue| (issue.code.clone(), issue.subject.clone(), issue.message.clone())
                        let:issue
                    >
                        <li data-severity=severity_attr(issue.severity)>
                            <span>
                                <b>{issue.subject.clone().unwrap_or_else(|| "出发前".to_owned())}</b>
                                " "
                                {issue.message.clone()}
                            </span>
                            <span class="state">{severity_label(issue.severity)}</span>
                        </li>
                    </For>
                </ul>
            </div>
            <div class="actions">
                <button class="ts-button" disabled=blocked on:click=move |_| on_launch.run(())>
                    "出发"
                </button>
                <p class="hint">{hint}</p>
            </div>
        </div>
        <aside>
            <section class="panel">
                <h2>"这次带什么"</h2>
                <p class="hint">"数组顺序就是加载顺序。"</p>
                <ul class="plan">
                    <For
                        each=move || detail.get().map(|detail| detail.mods).unwrap_or_default()
                        key=|row: &ModRow| format!("{}|{}|{}|{:?}", row.index, row.name, row.enabled, row.state)
                        let:row
                    >
                        <li>
                            <span class="mod-name">{row.name.clone()}</span>
                            <span
                                class="tag"
                                data-tone=if row.source == ModSourceKind::Bundled { "ok" } else { "mod" }
                            >
                                {if row.source == ModSourceKind::Bundled { "随包" } else { "N 网" }}
                            </span>
                            <span class="detail">{mod_detail(&row)}</span>
                            <div class="row-actions">
                                <label class="switch" style="white-space:nowrap">
                                    <input
                                        type="checkbox"
                                        prop:checked=row.enabled
                                        on:change=move |event| on_toggle.run((row.index, target_checked(&event)))
                                    />
                                    {if row.enabled { "启用" } else { "停用" }}
                                </label>
                                <button
                                    class="ts-button quiet small"
                                    aria-label=format!("上移 {}", row.name)
                                    on:click=move |_| on_move.run((row.index, row.index.saturating_sub(1)))
                                >
                                    "↑"
                                </button>
                                <button
                                    class="ts-button quiet small"
                                    aria-label=format!("下移 {}", row.name)
                                    on:click=move |_| on_move.run((row.index, row.index + 1))
                                >
                                    "↓"
                                </button>
                            </div>
                        </li>
                    </For>
                </ul>
            </section>
            {move || snapshot.get().map(|snapshot| view! { <Facts environment=snapshot.environment /> })}
        </aside>
    }
}

#[component]
fn Readiness(summary: PackSummary) -> impl IntoView {
    let present = summary.enabled_count.saturating_sub(summary.missing_count);
    let ratio = if summary.enabled_count == 0 {
        1.0
    } else {
        f64::from(present) / f64::from(summary.enabled_count)
    };
    view! {
        <div class="readiness" data-state=readiness_attr(summary.readiness)>
            <svg class="ring" viewBox="0 0 120 120" aria-hidden="true">
                <circle class="track" cx="60" cy="60" r="52"></circle>
                <circle
                    class="value"
                    cx="60"
                    cy="60"
                    r="52"
                    stroke-dasharray=format!("{RING_LENGTH:.2}")
                    stroke-dashoffset=format!("{:.2}", RING_LENGTH * (1.0 - ratio))
                ></circle>
            </svg>
            <p class="verdict">{readiness_text(summary.readiness)}</p>
            <p class="fraction">
                {format!("{} 个 Mod · {} 个启用 · {} 个在本地库", summary.mod_count, summary.enabled_count, present)}
            </p>
        </div>
    }
}

#[component]
fn Facts(environment: Environment) -> impl IntoView {
    let game = environment.game.version.unwrap_or_else(|| "读不到".to_owned());
    let me3 = environment.me3.version.unwrap_or_else(|| "读不到".to_owned());
    let account = environment
        .save_account
        .as_ref()
        .map(|account| account.steam_id.clone())
        .unwrap_or_else(|| "请到「存档」确认账号".to_owned());
    let save_dir = environment.save_account.map(|a| a.dir);
    view! {
        <section class="panel">
            <h2>"环境"</h2>
            <dl class="facts">
                <div>
                    <dt>"平台"</dt>
                    <dd>{environment.platform}</dd>
                </div>
                <div>
                    <dt>"游戏"</dt>
                    <dd>{game}</dd>
                </div>
                <div>
                    <dt>"me3"</dt>
                    <dd>{me3}</dd>
                </div>
                <div>
                    <dt>"存档账号"</dt>
                    <dd>{account}</dd>
                </div>
                {save_dir.map(|dir| view! {
                    <div>
                        <dt>"存档目录"</dt>
                        <dd style="overflow-wrap:anywhere;user-select:all">{dir}</dd>
                    </div>
                })}
                <div>
                    <dt>"数据目录"</dt>
                    <dd style="overflow-wrap:anywhere">{environment.data_dir}</dd>
                </div>
            </dl>
        </section>
    }
}
