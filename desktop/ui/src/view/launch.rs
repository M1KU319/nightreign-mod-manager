//! 首页与模组页共用宿主返回的整合包详情。未加载时保持启动按钮禁用。

use leptos::{html, prelude::*};
use nightferry_contract::{
    Environment, Issue, MatchHistory, ModKind, ModRow, ModSourceKind, ModState, PackDetail,
    PackSummary, Readiness, Severity, Snapshot,
};

use super::{matches::Recent, navigation::icon, target_checked, Page, Settlement};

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

fn mod_state_text(row: &ModRow) -> &'static str {
    match row.state {
        ModState::Ready => "本地已有",
        ModState::Missing => "本地库没有",
        ModState::Unverified if row.source == ModSourceKind::Bundled => "随包文件未校验",
        ModState::Unverified => "未声明哈希",
    }
}

fn mod_detail(row: &ModRow) -> String {
    if row.origin == "本地导入" {
        let kind = row.entry.as_deref().unwrap_or("游戏资源");
        let state = if row.state == ModState::Missing { " · 文件缺失" } else { "" };
        return format!("本地导入 · {kind}{state}");
    }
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
    parts.push(mod_state_text(row).to_owned());
    parts.join(" · ")
}


#[component]
pub(super) fn Launch(
    snapshot: RwSignal<Option<Snapshot>>,
    detail: RwSignal<Option<PackDetail>>,
    selected: RwSignal<Option<String>>,
    on_select: Callback<String>,
    on_toggle: Callback<(u32, bool)>,
    on_launch: Callback<()>,
    page: Page,
    exchange: Callback<&'static str>,
    history: RwSignal<Option<MatchHistory>>,
    settlement: Settlement,
) -> impl IntoView {
    let picker = NodeRef::<html::Dialog>::new();
    let checks = NodeRef::<html::Dialog>::new();
    let summary = Memo::new(move |_| detail.with(|d| d.as_ref().map(|d| d.summary.clone())));
    let state = move || summary.with(|s| s.as_ref().map(|s| s.readiness));
    let has_packs = move || snapshot.with(|s| s.as_ref().is_some_and(|s| !s.packs.is_empty()));
    let save_account = Memo::new(move |_| snapshot.with(|s| s.as_ref()?.environment.save_account.clone()));
    let bound = move || summary.with(|s| s.as_ref()?.bound_save.clone());
    let close = move || {
        for element in [picker, checks].into_iter().filter_map(|dialog| dialog.get()) {
            if element.open() { element.close(); }
        }
    };
    Effect::new(move |_| {
        if page.get() != "launch" { close(); }
    });

    view! {
        <section class="hero">
            <div class="scene">
                <img class="scene-art" src="preview/assets/cover.png" alt="" width="1672" height="941" />
                <div class="eyebrow"><span></span>"ELDEN RING"<span></span></div>
                <h1>"NIGHTREIGN"</h1>
                <div class="launch-status">
                    <button id="launch-checks" aria-haspopup="dialog" on:click=move |_| {
                        if let Some(dialog) = checks.get() { let _ = dialog.show_modal(); }
                    }>
                        {move || match state() {
                            Some(Readiness::Ready) => view! { <span class="green">{icon("ready",17)}"准备就绪"</span> }.into_any(),
                            other => {
                                let label = match other {
                                    Some(Readiness::Blocked) => "暂时无法启动",
                                    Some(_) => "查看启动提醒",
                                    None if !has_packs() => "尚未安装整合包",
                                    None => "正在检查",
                                };
                                view! { <span class="amber-text">{icon("alert",17)}{label}</span> }.into_any()
                            }
                        }}
                        {icon("right", 14)}
                    </button>
                    <span>"离线模式，不连接官方服务器"</span>
                </div>
                <div class="actions launch-tools">
                    <button id="launch-game" class="launch" disabled=move || !matches!(state(), Some(Readiness::Ready | Readiness::Attention))
                        on:click=move |_| on_launch.run(())>{icon("play", 22)}"启动游戏"</button>
                    <button class="hero-link import-primary" id="launch-import" on:click=move |_| exchange.run("local")>{icon("folder",18)}"导入本地模组"</button>
                    <button class="hero-link" id="launch-install" on:click=move |_| exchange.run("receive")>{icon("install",18)}"分享码安装"</button>
                    <button class="hero-link" id="launch-share" on:click=move |_| exchange.run("send")>{icon("share",18)}"分享模组"</button>
                </div>
            </div>
            <div class="config">
                <button class="picker" id="choose-pack" on:click=move |_| {
                    if !has_packs() { exchange.run("local"); }
                    else if let Some(dialog) = picker.get() { let _ = dialog.show_modal(); }
                }>
                    {icon("layers",25)}
                    <span><small>"当前整合包"</small>
                        <b class="title">{move || summary.with(|s| s.as_ref().map(|s| s.name.clone()))
                            .unwrap_or_else(|| if has_packs() { "读取中…".into() } else { "导入整合包".into() })}{icon("down",16)}</b>
                    </span>
                </button>
                <button class="picker" id="choose-save" on:click=move |_| page.set("saves")>
                    {icon("save",24)}
                    <span><small>"游戏存档"</small>
                        <b class:amber-text=move || bound().is_none()>{move || bound().unwrap_or_else(|| "请选择存档".into())}{icon("right",16)}</b>
                    </span>
                </button>
                <button class="picker" class:save-ok=move || save_account.get().is_some_and(|a| a.vanilla_present)
                    on:click=move |_| page.set("saves")>
                    {icon("shield",25)}
                    <span><small>{move || if save_account.get().is_some() { "已识别 Steam 账号" } else { "Steam 存档" }}</small>
                        <b>{move || match save_account.get() {
                            Some(a) if a.vanilla_present => "原版存档受保护",
                            Some(_) => "未找到原版存档",
                            None => "请确认存档位置",
                        }}</b>
                    </span>{icon("right",16)}
                </button>
            </div>
        </section>
        {move || summary.get().and_then(|s| s.issues.into_iter().find(|i| i.severity == Severity::Blocker))
            .map(|issue| view! {
                <button class="launch-issue" on:click=move |_| {
                    if let Some(dialog) = checks.get() { let _ = dialog.show_modal(); }
                }>{icon("info",16)}<span>{issue.message}</span>{icon("right",16)}</button>
            })}
        <div class="overview">
            <section class="panel quick-mods">
                <header>
                    <h2>"常用模组"</h2>
                    <button class="text-button" on:click=move |_| page.set("packs")>"管理模组"{icon("right",15)}</button>
                </header>
                <ModList detail=detail on_toggle=on_toggle exchange=exchange />
            </section>
            <Recent snapshot=snapshot history=history settlement=settlement page=page />
        </div>
        <dialog class="picker-dialog" aria-labelledby="pack-heading" node_ref=picker>
            <header><h2 id="pack-heading">"选择整合包"</h2>
                <button class="icon-button" aria-label="关闭" on:click=move |_| close()>{icon("close",18)}</button>
            </header>
            <div class="pack-options">
                <For
                    each=move || snapshot.with(|s| s.as_ref().map(|s| s.packs.clone()).unwrap_or_default())
                    key=|p: &PackSummary| (p.id.clone(), p.name.clone(), p.enabled_count, p.mod_count, p.bound_save.clone())
                    let:pack
                >
                    {{
                        let id = pack.id.clone();
                        let active = id.clone();
                        view! {
                            <label>
                                <input type="radio" name="launch-pack" value=id.clone()
                                    prop:checked=move || selected.get().as_ref() == Some(&active)
                                    on:change=move |_| { on_select.run(id.clone()); close(); } />
                                <span><b>{pack.name}</b>
                                    <small>{format!("{} / {} 已启用 · {}",pack.enabled_count,pack.mod_count,pack.bound_save.unwrap_or_else(|| "未绑定存档".into()))}</small>
                                </span>
                            </label>
                        }
                    }}
                </For>
            </div>
            <button class="btn outline" on:click=move |_| {close(); exchange.run("new");}>{icon("plus",16)}"新建整合包"</button>
        </dialog>
        <dialog class="picker-dialog" aria-labelledby="checks-heading" node_ref=checks>
            <header><h2 id="checks-heading">"启动检查"</h2>
                <button class="icon-button" aria-label="关闭" on:click=move |_| close()>{icon("close",18)}</button>
            </header>
            <ul class="checks">
                <For each=move || summary.get().map(|s| s.issues).unwrap_or_default()
                    key=|i: &Issue| (i.code.clone(),i.subject.clone(),i.message.clone())
                    let:issue>
                    <li data-severity=severity_attr(issue.severity)>
                        <span><b>{issue.subject.unwrap_or_else(|| "启动前".into())}</b>" "{issue.message}</span>
                        <span class="state">{severity_label(issue.severity)}</span>
                    </li>
                </For>
            </ul>
            {move || match summary.get() {
                None => Some("先安装整合包，再到存档页绑定副本。"),
                Some(s) if s.issues.is_empty() => Some("检查通过，可以启动游戏。"),
                _ => None
            }}
            <button class="btn outline" on:click=move |_| { close(); page.set("logs"); }>"查看环境与启动记录"</button>
        </dialog>
    }
}

#[component]
pub(super) fn Mods(
    detail: RwSignal<Option<PackDetail>>,
    page: Page,
    exchange: Callback<&'static str>,
    on_toggle: Callback<(u32, bool)>,
    on_move: Callback<(u32, u32)>,
) -> impl IntoView {
    view! {
        <div class="section-title">
            <div><h1>"模组"</h1><p>"从上到下依次加载。切换开关或顺序后会自动保存。"</p></div>
            <div class="actions">
                <button class="btn outline" on:click=move |_| exchange.run("send")>{icon("share",18)}"分享模组"</button>
                <button class="btn outline" on:click=move |_| exchange.run("receive")>{icon("install",18)}"分享码安装"</button>
                <button class="btn primary" id="mods-import" on:click=move |_| exchange.run("local")>{icon("folder",18)}"导入本地模组"</button>
            </div>
        </div>
        <section class="panel wide-panel">
            <header>
                <h2>{move || detail.with(|d| d.as_ref().map(|d| d.summary.name.clone())).unwrap_or_else(|| "当前整合包".into())}</h2>
                <div class="actions">
                    <button class="text-button" id="mods-update" hidden=move || detail.get().is_none() on:click=move |_| exchange.run("update")>{icon("exchange",16)}"更新整合包"</button>
                    <button class="text-button" on:click=move |_| page.set("launch")>"返回首页"{icon("right",15)}</button>
                </div>
            </header>
            <ModList detail=detail on_toggle=on_toggle on_move=on_move exchange=exchange />
        </section>
    }
}

#[component]
fn ModList(
    detail: RwSignal<Option<PackDetail>>,
    on_toggle: Callback<(u32, bool)>,
    exchange: Callback<&'static str>,
    #[prop(optional)] on_move: Option<Callback<(u32, u32)>>,
) -> impl IntoView {
    let full = on_move.is_some();
    let count = move || detail.with(|d| d.as_ref().map_or(0, |d| d.mods.len()));
    view! {
        {move || (count() == 0).then(|| view! {
            <div class="empty-state">
                {icon("cube",32)}<p>"还没有模组"</p>
                <button class="btn outline" on:click=move |_| exchange.run("local")>{icon("folder",17)}"导入文件或文件夹"</button>
            </div>
        })}
        <ul class="plan" class:mod-list=full>
            <For
                each=move || detail.with(|d| d.as_ref().map(|d| d.mods.iter()
                    .take(if full { usize::MAX } else { 3 }).cloned().collect::<Vec<_>>()).unwrap_or_default())
                key=|row: &ModRow| (row.index, row.name.clone(), mod_detail(row))
                let:row
            >
                {{
                    let index = row.index;
                    let enabled = move || detail.with(|d| d.as_ref()
                        .and_then(|d| d.mods.get(index as usize)).is_some_and(|r| r.enabled));
                    let (color, glyph) = match (row.kind, row.source) {
                        (ModKind::Native, _) => ("blue", "swords"),
                        (_, ModSourceKind::Bundled) => ("jade", "compass"),
                        _ => ("amber", "cube"),
                    };
                    let info = mod_detail(&row);
                    let name = row.name.clone();
                    let conflict_name = row.name.clone();
                    view! {
                        <li class="mod-row" class:disabled-mod=move || !enabled()>
                            {full.then(|| view! { <span class="order">{format!("{:02}",index+1)}</span> })}
                            <span class=format!("mod-icon {color}")>{icon(glyph,26)}</span>
                            <span class="mod-label">
                                <b class="mod-name">{row.name.clone()}</b><small title=info>{mod_detail(&row)}</small>
                                {move || detail.with(|d| d.as_ref()?.summary.issues.iter()
                                    .find(|i| i.code == "mod-overlap" && i.subject.as_ref() == Some(&conflict_name))
                                    .map(|i| view!{ <small class="mod-conflict">{i.message.clone()}</small> }))}
                            </span>
                            {on_move.map(|change| view! {
                                <div class="row-controls">
                                    <button class="icon-button" aria-label=format!("上移 {}",row.name)
                                        disabled=index==0 on:click=move |_| change.run((index,index.saturating_sub(1)))>{icon("up",18)}</button>
                                    <button class="icon-button" aria-label=format!("下移 {}",row.name)
                                        disabled=move || { index as usize + 1 >= count() } on:click=move |_| change.run((index,index+1))>{icon("down",18)}</button>
                                </div>
                            })}
                            <label class="switch">
                                <input type="checkbox" role="switch" aria-label=name prop:checked=enabled
                                    on:change=move |event| on_toggle.run((index,target_checked(&event))) />
                                <span aria-hidden="true"></span>
                            </label>
                        </li>
                    }
                }}
            </For>
        </ul>
    }
}

#[component]
pub(super) fn Facts(environment: Environment) -> impl IntoView {
    let game = environment.game.version.unwrap_or_else(|| "读不到".to_owned());
    let me3 = match (environment.me3.bundled, environment.me3.installed, environment.me3.version) {
        (true, true, Some(version)) => format!("内置 me3 {version} · 已就绪"),
        (true, _, _) => "内置 me3 文件缺失或损坏，请重新安装 NIGHTFERRY。".to_owned(),
        (false, false, _) => "未找到 me3".to_owned(),
        (false, true, version) => format!("me3 {}", version.unwrap_or_else(|| "版本未知".to_owned())),
    };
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
                    <dt>"模组加载器"</dt>
                    <dd id="loader-status">{me3}</dd>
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
