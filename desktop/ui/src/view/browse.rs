//! 浏览页：N 网榜单（热门 / 月榜 / 最近更新）、缓存时间提示与没有 API key 的状态。
//!
//! 数据全部来自宿主 `browse_list` 命令；卡片只做展示，不提供“加入整合包”。
//! 榜单字段与月榜口径尚未用真实 API key 实测，界面上明确提示；示例数据会标明是占位。

use leptos::{prelude::*, task::spawn_local};
use nightferry_contract::{BrowseItem, BrowseKind, BrowseList, BrowseSource};
use wasm_bindgen::JsValue;

use super::format_time;
use crate::ipc::{invoke, object};

const KINDS: [(BrowseKind, &str); 3] = [
    (BrowseKind::Trending, "热门"),
    (BrowseKind::Monthly, "月榜"),
    (BrowseKind::LatestUpdated, "最近更新"),
];

fn kind_slug(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Trending => "trending",
        BrowseKind::Monthly => "monthly",
        BrowseKind::LatestUpdated => "latestUpdated",
    }
}

fn kind_label(kind: BrowseKind) -> &'static str {
    KINDS
        .into_iter()
        .find(|(candidate, _)| *candidate == kind)
        .map(|(_, label)| label)
        .unwrap_or("榜单")
}

fn kind_hint(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Trending => "N 网热门榜（trending.json）。",
        BrowseKind::Monthly => "月榜：N 网 v1 没有月度热度榜单端点，宿主用近一月更新列表近似（口径未核实）。",
        BrowseKind::LatestUpdated => "N 网最近更新（latest_updated.json）。",
    }
}

/// 简单的千分位；不依赖 Intl。
fn count_text(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn initial(item: &BrowseItem) -> String {
    item.name
        .chars()
        .find(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_owned())
}

#[component]
pub(super) fn Browse() -> impl IntoView {
    let kind = RwSignal::new(BrowseKind::Trending);
    let list = RwSignal::new(None::<BrowseList>);
    let error = RwSignal::new(None::<String>);
    let loading = RwSignal::new(false);

    let load = move |kind: BrowseKind, refresh: bool| {
        loading.set(true);
        error.set(None);
        spawn_local(async move {
            let request = object(&[
                ("kind", JsValue::from_str(kind_slug(kind))),
                ("refresh", JsValue::from_bool(refresh)),
            ]);
            match invoke::<BrowseList>("browse_list", object(&[("request", request)])).await {
                Ok(value) => {
                    list.set(Some(value));
                    error.set(None);
                }
                Err(message) => {
                    list.set(None);
                    error.set(Some(message));
                }
            }
            loading.set(false);
        });
    };

    // 切换榜单时取一次；命中缓存时宿主不会访问网络。
    Effect::new(move |_| {
        load(kind.get(), false);
    });

    let on_refresh = move |_: web_sys::MouseEvent| {
        load(kind.get_untracked(), true);
    };

    view! {
        <div class="page-head">
            <div>
                <h1>"浏览"</h1>
                <p>"N 网热门、月榜与最近更新。榜单缓存在本机，遵守按小时和按天的限流。"</p>
            </div>
            <div class="tools">
                <div class="segmented" role="radiogroup" aria-label="榜单">
                    {KINDS
                        .into_iter()
                        .map(|(value, label)| {
                            view! {
                                <label>
                                    <input
                                        type="radio"
                                        name="browse-kind"
                                        value=kind_slug(value)
                                        prop:checked=move || kind.get() == value
                                        on:change=move |_| kind.set(value)
                                    />
                                    {label}
                                </label>
                            }
                        })
                        .collect_view()}
                </div>
                <button id="browse-refresh" class="ts-button quiet" disabled=move || loading.get() on:click=on_refresh>
                    {move || if loading.get() { "读取中…" } else { "刷新" }}
                </button>
            </div>
        </div>
        <p class="hint">{move || kind_hint(kind.get())}</p>
        <p class="notice" data-tone="warn">
            <b>"字段未核实"</b>
            "榜单端点与响应字段按公开资料核对，尚未用真实 N 网 API key 实测；字段变化导致解析失败时页面会提示。"
        </p>
        {move || {
            let current_error = error.get();
            let current_list = list.get();
            let is_loading = loading.get();
            if let Some(message) = current_error {
                if message.contains("API key") {
                    return view! {
                        <div class="panel" id="browse-no-key">
                            <div class="row">
                                <h2>"没有 N 网 API key"</h2>
                                <span class="tag" data-tone="warn">"未连接"</span>
                            </div>
                            <p>"浏览榜单需要你自己的 N 网 API key。在“分享与安装”页的“N 网账号”里保存（或设置 NEXUS_API_KEY 环境变量），再回来点“刷新”。"</p>
                            <p class="hint">"这里不会使用他人的公共 key；榜单结果只缓存在本机。"</p>
                        </div>
                    }
                        .into_any();
                }
                return view! {
                    <p class="notice" data-tone="bad" role="alert">
                        <b>"读取榜单失败"</b>
                        {message}
                    </p>
                }
                    .into_any();
            }
            match current_list {
                Some(value) => render_list(value).into_any(),
                None if is_loading => view! { <p class="hint">"正在读取榜单…"</p> }.into_any(),
                None => view! { <p class="hint">"还没有榜单数据。"</p> }.into_any(),
            }
        }}
    }
}

fn render_list(list: BrowseList) -> impl IntoView {
    let fetched = format_time(list.fetched_unix_ms);
    let source = match list.source {
        BrowseSource::Cache => "来自本地缓存",
        BrowseSource::Network => "刚从 N 网获取",
    };
    let kind = list.kind;
    let sample = list.sample;
    let note = list.note;
    let items = list.items;
    view! {
        <div class="panel" id="browse-result" data-kind=kind_slug(kind)>
            <div class="row">
                <h2>{kind_label(kind)}</h2>
                <span class="tag" data-tone=if sample { "warn" } else { "ok" }>
                    {if sample { "占位示例" } else { "N 网" }}
                </span>
                <span class="hint">{format!("{source} · 缓存时间 {fetched}")}</span>
            </div>
            {if sample {
                view! {
                    <p class="notice" data-tone="warn">
                        <b>"占位示例"</b>
                        "以下条目是占位示例数据，不是 N 网的真实榜单。"
                    </p>
                }
                    .into_any()
            } else {
                view! { <span></span> }.into_any()
            }}
            {note.map(|note| view! { <p class="hint">{note}</p> })}
            {if items.is_empty() {
                view! { <p class="hint">"这个榜单暂时没有条目。"</p> }.into_any()
            } else {
                view! {
                    <div class="browse" role="list">
                        {items
                            .into_iter()
                            .map(|item| {
                                view! {
                                    <article class="mod-card" role="listitem">
                                        <div class="thumb" aria-hidden="true">{initial(&item)}</div>
                                        <div class="row">
                                            <h3>{item.name.clone()}</h3>
                                            {sample
                                                .then(|| view! { <span class="tag" data-tone="warn">"占位"</span> })}
                                        </div>
                                        {if item.summary.is_empty() {
                                            view! { <span></span> }.into_any()
                                        } else {
                                            view! { <p>{item.summary.clone()}</p> }.into_any()
                                        }}
                                        <div class="meta">
                                            <span>{format!("下载 {}", count_text(item.downloads))}</span>
                                            <span>{format!("赞同 {}", count_text(item.endorsements))}</span>
                                            <span>
                                                {format!(
                                                    "更新 {}",
                                                    item.updated_unix_ms
                                                        .map(format_time)
                                                        .unwrap_or_else(|| "未知".to_owned())
                                                )}
                                            </span>
                                        </div>
                                        <p class="hint">
                                            {format!("Mod {} · {}", item.mod_id, item.author)}
                                            {if item.version.is_empty() {
                                                String::new()
                                            } else {
                                                format!(" · v{}", item.version)
                                            }}
                                        </p>
                                    </article>
                                }
                            })
                            .collect_view()}
                    </div>
                }
                    .into_any()
            }}
        </div>
    }
}
