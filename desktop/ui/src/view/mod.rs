//! 桌面端的导航、宿主事件和页面共享状态。

mod browse;
mod launch;
mod local;
mod logs;
mod matches;
mod navigation;
mod packs;
mod saves;
mod share;

use self::{browse::Browse, launch::Launch, logs::Logs, matches::Matches, packs::Packs, saves::Saves, share::Share};
use leptos::{prelude::*, task::spawn_local};
use nightferry_contract::{AppEvent, LaunchRecord, MatchHistory, PackDetail, Snapshot};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Event, HtmlInputElement, HtmlSelectElement};

use crate::ipc::{self, invoke, object};

/// 宿主发往界面的事件名，契约里写死了。
const EVENT_NAME: &str = "nightferry://event";

type Page = RwSignal<&'static str>;
type Settlement = RwSignal<Option<(String, Option<String>)>>;
type ShareIntent = RwSignal<Option<(&'static str, Option<String>)>>;

pub(super) fn target_value(event: &Event) -> String {
    event
        .target()
        .and_then(|target| target.dyn_into::<HtmlSelectElement>().ok())
        .map(|select| select.value())
        .unwrap_or_default()
}

pub(super) fn target_checked(event: &Event) -> bool {
    event
        .target()
        .and_then(|target| target.dyn_into::<HtmlInputElement>().ok())
        .map(|input| input.checked())
        .unwrap_or(false)
}

/// 契约里可空的字段：没有值就传 `null`。
pub(super) fn optional(value: Option<String>) -> JsValue {
    match value {
        Some(value) => JsValue::from_str(&value),
        None => JsValue::NULL,
    }
}

pub(super) fn account_id(snapshot: RwSignal<Option<Snapshot>>) -> Option<String> {
    snapshot.with(|value| value.as_ref()?.environment.save_account.as_ref().map(|a| a.steam_id.clone()))
}

#[component]
pub(super) fn CopyPath(path: String) -> impl IntoView {
    let hint = RwSignal::new("复制路径");
    view! {
        <button type="button" class="ts-button quiet small copy-path" on:click=move |_| {
            let value = path.clone();
            spawn_local(async move {
                let result = if ipc::copy_text(&value).await.is_ok() { "已复制" } else { "请手动选中路径复制" };
                hint.try_set(result);
            });
        }>{move || hint.get()}</button>
    }
}

pub(super) fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    const UNITS: [&str; 3] = ["KB", "MB", "GB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

pub(super) fn format_time(unix_ms: i64) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(unix_ms as f64));
    let pad = |value: u32| format!("{value:02}");
    format!(
        "{}-{} {}:{}",
        pad(date.get_month() + 1),
        pad(date.get_date()),
        pad(date.get_hours()),
        pad(date.get_minutes())
    )
}

#[component]
pub fn App() -> impl IntoView {
    let snapshot = RwSignal::new(None::<Snapshot>);
    let detail = RwSignal::new(None::<PackDetail>);
    let selected = RwSignal::new(None::<String>);
    let page = RwSignal::new("launch");
    let history = RwSignal::new(None::<MatchHistory>);
    let intent = ShareIntent::new(None);
    let importer = local::Importer::new();
    let message = RwSignal::new(None::<String>);
    let settlement = RwSignal::new(None::<(String, Option<String>)>);

    // N 网授权是可选的：没有 key 时不出现浏览页。
    let nexus_authorized = move || {
        snapshot
            .get()
            .map(|snapshot| snapshot.environment.nexus.api_key_present)
            .unwrap_or(false)
    };

    // 切换整合包或账号后，忽略仍在返回途中的旧详情。
    let revision = RwSignal::new(0_u64);
    let load_detail = move |pack_id: String| {
        let token = revision.get_untracked() + 1;
        revision.set(token);
        spawn_local(async move {
            let request = object(&[("packId", JsValue::from_str(&pack_id))]);
            let result = invoke::<PackDetail>("pack_detail", object(&[("request", request)])).await;
            if revision.get_untracked() != token || selected.get_untracked().as_ref() != Some(&pack_id) {
                return;
            }
            match result {
                Ok(value) if selected.get_untracked().as_ref() == Some(&value.summary.id) => detail.set(Some(value)),
                Ok(_) => (),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let load_snapshot = move || {
        spawn_local(async move {
            match invoke::<Snapshot>("snapshot", JsValue::NULL).await {
                Ok(value) => {
                    if !value.packs.iter().any(|p| Some(&p.id) == selected.get_untracked().as_ref()) {
                        let first = value.packs.first().map(|pack| pack.id.clone());
                        selected.set(value.active_pack_id.clone().or(first));
                    }
                    snapshot.set(Some(value));
                }
                Err(error) => message.set(Some(error)),
            }
        });
    };

    // 启动：取一次快照，订阅宿主事件。状态变了、出发记录变了，都重新取。
    Effect::new(move |_| {
        load_snapshot();
        spawn_local(async move {
            let _ = ipc::listen(EVENT_NAME, move |text| {
                match serde_json::from_str::<AppEvent>(&text) {
                    Ok(AppEvent::StateChanged { .. } | AppEvent::LaunchChanged { .. }) => {
                        load_snapshot();
                        if let Some(pack_id) = selected.get_untracked() {
                            load_detail(pack_id);
                        }
                    }
                    Ok(AppEvent::Settlement { steam_id, match_id }) => settlement.set(Some((steam_id, match_id))),
                    Ok(AppEvent::JobProgress { job_id, phase, completed, message: label, .. }) if phase == "local-scan" => {
                        importer.progress.set(Some((job_id, format!("{label} · {}", format_bytes(completed)))));
                    }
                    Ok(AppEvent::MatchesChanged { steam_id }) => settlement.set(Some((steam_id, None))),
                    Ok(AppEvent::MatchImportFailed { steam_id, message: reason })
                        if snapshot.with_untracked(|s| s.as_ref().and_then(|s| s.environment.save_account.as_ref()).is_some_and(|a| a.steam_id == steam_id)) =>
                    {
                        message.set(Some(reason));
                    }
                    _ => {}
                }
            })
            .await;
        });
    });

    // 账号变化时，整合包即使没换也要刷新绑定和可启动状态。
    let account = Memo::new(move |_| account_id(snapshot));
    let meter = Memo::new(move |_| snapshot.with(|s| s.as_ref().map(|s| s.environment.damage_meter.enabled)));
    Effect::new(move |_| {
        account.track();
        meter.track();
        detail.set(None);
        if let Some(pack_id) = selected.get() {
            load_detail(pack_id);
        }
    });

    // key 被清掉时浏览页消失：把当前页切回分享页，免得停在一个看不见的页面上。
    Effect::new(move |_| {
        if page.get() == "browse" && !nexus_authorized() {
            page.set("share");
        }
    });

    let on_select = Callback::new(move |pack_id: String| {
        let previous = selected.get_untracked();
        selected.set(Some(pack_id.clone()));
        spawn_local(async move {
            let request = object(&[("packId", JsValue::from_str(&pack_id))]);
            if let Err(error) = invoke::<()>("activate_pack", object(&[("request", request)])).await
                && selected.get_untracked().as_ref() == Some(&pack_id)
            {
                selected.set(previous);
                message.set(Some(error));
            }
        });
    });

    let on_toggle = Callback::new(move |(index, enabled): (u32, bool)| {
        let Some(pack_id) = selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            let request = object(&[
                ("packId", JsValue::from_str(&pack_id)),
                ("index", JsValue::from_f64(f64::from(index))),
                ("enabled", JsValue::from_bool(enabled)),
            ]);
            match invoke::<PackDetail>("set_mod_enabled", object(&[("request", request)])).await {
                Ok(value) if selected.get_untracked().as_ref() == Some(&value.summary.id) => detail.set(Some(value)),
                Ok(_) => (),
                Err(error) => message.set(Some(error)),
            }
        });
    });

    let on_move = Callback::new(move |(from, to): (u32, u32)| {
        let Some(pack_id) = selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            let request = object(&[
                ("packId", JsValue::from_str(&pack_id)),
                ("from", JsValue::from_f64(f64::from(from))),
                ("to", JsValue::from_f64(f64::from(to))),
            ]);
            match invoke::<PackDetail>("move_mod", object(&[("request", request)])).await {
                Ok(value) if selected.get_untracked().as_ref() == Some(&value.summary.id) => detail.set(Some(value)),
                Ok(_) => (),
                Err(error) => message.set(Some(error)),
            }
        });
    });

    let on_launch = Callback::new(move |()| {
        let Some(pack_id) = selected.get_untracked() else {
            return;
        };
        let steam_id = account.get_untracked().unwrap_or_default();
        spawn_local(async move {
            let request = object(&[
                ("packId", JsValue::from_str(&pack_id)),
                ("steamId", JsValue::from_str(&steam_id)),
            ]);
            match invoke::<LaunchRecord>("launch", object(&[("request", request)])).await {
                Ok(record) => message.set(Some(format!("已出发：{} · {}", record.pack_name, record.save_file))),
                Err(error) => message.set(Some(error)),
            }
        });
    });

    let exchange = Callback::new(move |action: &'static str| {
        if matches!(action, "local" | "new" | "update") {
            importer.show(action, vec![]);
            return;
        }
        intent.set(Some((action, selected.get_untracked())));
        page.set("share");
    });
    Effect::new(move |_| {
        page.track();
        if let Some(root) = document().document_element() {
            root.set_scroll_top(0);
        }
    });

    view! {
        <div class="client">
            <navigation::Navigation page=page snapshot=snapshot />
            <main id="main" class="frame" tabindex="-1">
                {move || message.get().map(|text| view! {
                    <div class="flash" role="status">
                        <span>{text}</span>
                        <button class="icon-button" aria-label="关闭通知" on:click=move |_| message.set(None)>{navigation::icon("close",18)}</button>
                    </div>
                })}
                <section class="view" data-single id="view-launch" data-view="launch" aria-label="首页" hidden=move || page.get() != "launch">
                    <Launch
                        snapshot=snapshot
                        detail=detail
                        selected=selected
                        on_select=on_select
                        on_toggle=on_toggle
                        on_launch=on_launch
                        page=page
                        exchange=exchange
                        history=history
                        settlement=settlement
                    />
                </section>
                <section class="view" data-single id="view-saves" data-view="saves" aria-label="存档" hidden=move || page.get() != "saves">
                    <Saves snapshot=snapshot selected=selected message=message />
                </section>
                <section class="view" data-single id="view-packs" data-view="packs" aria-label="模组" hidden=move || page.get() != "packs">
                    <launch::Mods detail=detail page=page exchange=exchange on_move=on_move on_toggle=on_toggle />
                    <Packs snapshot=snapshot selected=selected on_select=on_select exchange=exchange />
                </section>
                <section class="view" data-single id="view-share" data-view="share" aria-label="分享与安装" hidden=move || page.get() != "share">
                    <Share page=page intent=intent selected=selected importer=importer />
                </section>
                <section
                    class="view"
                    data-single
                    id="view-browse"
                    data-view="browse"
                    aria-label="浏览"
                    hidden=move || page.get() != "browse" || !nexus_authorized()
                >
                    {move || nexus_authorized().then(|| view! { <Browse /> })}
                </section>
                <section class="view" data-single id="view-matches" data-view="matches" aria-label="战绩" hidden=move || page.get() != "matches">
                    <Matches snapshot=snapshot selected=selected page=page message=message settlement=settlement history=history />
                </section>
                <section class="view" data-single id="view-logs" data-view="logs" aria-label="记录" hidden=move || page.get() != "logs">
                    <Logs snapshot=snapshot />
                    {move || snapshot.get().map(|s| view! { <launch::Facts environment=s.environment /> })}
                </section>
            </main>
            <StatusBar snapshot=snapshot />
            <local::LocalImport importer=importer snapshot=snapshot selected=selected exchange=exchange
                installed=Callback::new(move |result: nightferry_contract::LocalInstallResult| {
                    let bound = snapshot.with_untracked(|s| s.as_ref().and_then(|s| s.packs.iter()
                        .find(|p| p.id == result.pack_id)).is_some_and(|p| p.bound_save.is_some()));
                    let next = if bound { "已保留绑定的存档。" } else { "启动前请到「存档」绑定副本。" };
                    message.set(Some(format!("「{}」已选中，新增 {} 个，更新 {} 个。{next}", result.name, result.added, result.updated)));
                    detail.set(None);
                    selected.set(Some(result.pack_id));
                    page.set("packs");
                    load_snapshot();
                })
            />
        </div>
    }
}

#[component]
fn StatusBar(snapshot: RwSignal<Option<Snapshot>>) -> impl IntoView {
    view! {
        <footer class="frame statusbar" id="statusbar">
            {move || {
                let Some(snapshot) = snapshot.get() else {
                    return view! { <div class="env"></div> }.into_any();
                };
                let environment = snapshot.environment;
                let game = environment.game.version.unwrap_or_else(|| "读不到版本".to_owned());
                let loader = if environment.me3.bundled { "内置 me3" } else { "me3" };
                let me3 = match (environment.me3.installed, environment.me3.version) {
                    (true, Some(version)) => version,
                    _ if environment.me3.bundled => "需要修复".to_owned(),
                    (true, None) => "读不到版本".to_owned(),
                    _ => "未找到".to_owned(),
                };
                let running = if environment.game_running { "运行中" } else { "未运行" };
                view! {
                    <div class="env">
                        <span>
                            <b>"游戏"</b>
                            {format!(" {game}")}
                        </span>
                        <span>
                            <b>{loader}</b>
                            {format!(" {me3}")}
                        </span>
                        <span>
                            <b>"游戏进程"</b>
                            {format!(" {running}")}
                        </span>
                    </div>
                    <span>{if snapshot.sample { "演示数据 · 夹具环境" } else { "" }}</span>
                }
                    .into_any()
            }}
        </footer>
    }
}
