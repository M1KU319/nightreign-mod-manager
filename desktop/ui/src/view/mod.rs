//! 桌面视图、导航、事件与共享状态。
//!
//! 样式直接用原型 `design/` 里的 tokens.css 和 app.css，类名保持一致。
//!
//! # 板块与文件归属
//!
//! 每个页面一个文件，只改自己页面的文件。公共的东西（外壳、导航、状态栏、
//! 格式化函数）在这个文件里，要动先在对话里说明。

mod browse;
mod launch;
mod logs;
mod matches;
mod packs;
mod saves;
mod share;

use self::{browse::Browse, launch::Launch, logs::Logs, matches::Matches, packs::Packs, saves::Saves, share::Share};
use leptos::{prelude::*, task::spawn_local};
use nightferry_contract::{AppEvent, LaunchRecord, PackDetail, Snapshot};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Event, HtmlInputElement, HtmlSelectElement};

use crate::ipc::{self, invoke, object};

/// 宿主发往界面的事件名，契约里写死了。
const EVENT_NAME: &str = "nightferry://event";

/// 第三个字段为真表示这一页需要 N 网授权：没有 key 时不出现在导航里。
const PAGES: [(&str, &str, bool); 7] = [
    ("launch", "出发", false),
    ("saves", "存档", false),
    ("packs", "整合包", false),
    ("share", "分享与安装", false),
    ("browse", "浏览", true),
    ("matches", "战绩", false),
    ("logs", "记录", false),
];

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
    let message = RwSignal::new(None::<String>);
    let settlement = RwSignal::new(None::<(String, Option<String>)>);

    // N 网授权是可选的：没有 key 时不出现浏览页。
    let nexus_authorized = move || {
        snapshot
            .get()
            .map(|snapshot| snapshot.environment.nexus.api_key_present)
            .unwrap_or(false)
    };

    let load_detail = move |pack_id: String| {
        spawn_local(async move {
            let request = object(&[("packId", JsValue::from_str(&pack_id))]);
            match invoke::<PackDetail>("pack_detail", object(&[("request", request)])).await {
                Ok(value) => detail.set(Some(value)),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let load_snapshot = move || {
        spawn_local(async move {
            match invoke::<Snapshot>("snapshot", JsValue::NULL).await {
                Ok(value) => {
                    if selected.get_untracked().is_none() {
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
    Effect::new(move |_| {
        account.track();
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

    let on_select = Callback::new(move |pack_id: String| selected.set(Some(pack_id)));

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
                Ok(value) => detail.set(Some(value)),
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
                Ok(value) => detail.set(Some(value)),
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

    view! {
        <div class="app">
            <div class="rail">
                <nav data-ts-menu aria-label="主导航">
                    <a class="brand" href="#launch" rel="home">
                        <small>"NIGHTFERRY"</small>
                        <b>"夜渡"</b>
                    </a>
                    {move || {
                        PAGES
                            .into_iter()
                            .filter(|(_, _, needs_key)| !needs_key || nexus_authorized())
                            .map(|(id, label, _)| {
                                view! {
                                    <a
                                        href=format!("#{id}")
                                        aria-current=move || (page.get() == id).then_some("page")
                                        on:click=move |event: web_sys::MouseEvent| {
                                            event.prevent_default();
                                            page.set(id);
                                        }
                                    >
                                        <span>{label}</span>
                                    </a>
                                }
                            })
                            .collect_view()
                    }}
                </nav>
                <p class="rail-note">
                    <b>"Mod 环境"</b>
                    "start_online = false，不连官方服"
                </p>
            </div>
            <main id="main">
                {move || message.get().map(|text| view! { <p class="flash" role="status">{text}</p> })}
                {move || {
                    snapshot
                        .get()
                        .filter(|snapshot| snapshot.sample)
                        .map(|_| {
                            view! {
                                <p class="notice" data-tone="warn">
                                    <b>"演示数据"</b>
                                    "没有真实游戏：宿主用的是夹具环境，存档和整合包都是示例。"
                                </p>
                            }
                        })
                }}
                <section
                    class="view"
                    id="view-launch"
                    data-view="launch"
                    aria-label="出发"
                    hidden=move || page.get() != "launch"
                >
                    <Launch
                        snapshot=snapshot
                        detail=detail
                        selected=selected
                        on_select=on_select
                        on_toggle=on_toggle
                        on_move=on_move
                        on_launch=on_launch
                    />
                </section>
                <section class="view" data-single id="view-saves" data-view="saves" aria-label="存档" hidden=move || page.get() != "saves">
                    <Saves snapshot=snapshot selected=selected message=message />
                </section>
                <section class="view" data-single id="view-packs" data-view="packs" aria-label="整合包" hidden=move || page.get() != "packs">
                    <Packs snapshot=snapshot />
                </section>
                <section class="view" data-single id="view-share" data-view="share" aria-label="分享与安装" hidden=move || page.get() != "share">
                    <Share page=page />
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
                    <Matches snapshot=snapshot page=page message=message settlement=settlement />
                </section>
                <section class="view" data-single id="view-logs" data-view="logs" aria-label="记录" hidden=move || page.get() != "logs">
                    <Logs snapshot=snapshot />
                </section>
            </main>
            <StatusBar snapshot=snapshot />
        </div>
    }
}

#[component]
fn StatusBar(snapshot: RwSignal<Option<Snapshot>>) -> impl IntoView {
    view! {
        <footer class="statusbar" id="statusbar">
            {move || {
                let Some(snapshot) = snapshot.get() else {
                    return view! { <div class="env"></div> }.into_any();
                };
                let environment = snapshot.environment;
                let game = environment.game.version.unwrap_or_else(|| "读不到版本".to_owned());
                let me3 = environment.me3.version.unwrap_or_else(|| "读不到版本".to_owned());
                let running = if environment.game_running { "运行中" } else { "未运行" };
                view! {
                    <div class="env">
                        <span>
                            <b>"游戏"</b>
                            {format!(" {game}")}
                        </span>
                        <span>
                            <b>"me3"</b>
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
