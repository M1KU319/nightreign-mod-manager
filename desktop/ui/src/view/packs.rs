//! 整合包页：磁盘上的整合包列表与 `pack.toml` 只读预览。
//!
//! 导入导出、从磁盘新建整合包留给下一轮；这一页只读。

use leptos::{prelude::*, task::spawn_local};
use nightferry_contract::{PackSummary, Readiness, Snapshot};
use wasm_bindgen::JsValue;

use crate::ipc::{invoke, object};

fn readiness_badge(readiness: Readiness) -> (&'static str, &'static str) {
    match readiness {
        Readiness::Ready => ("就绪", "ok"),
        Readiness::Attention => ("需要留意", "warn"),
        Readiness::Blocked => ("被拦住", "bad"),
    }
}

#[component]
pub(super) fn Packs(
    snapshot: RwSignal<Option<Snapshot>>,
    selected: RwSignal<Option<String>>,
    on_select: Callback<String>,
) -> impl IntoView {
    let packs = RwSignal::new(Vec::<PackSummary>::new());
    let loaded = RwSignal::new(false);
    let preview_id = RwSignal::new(None::<String>);
    let preview = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);

    let on_preview = Callback::new(move |pack_id: String| {
        preview_id.set(Some(pack_id.clone()));
        error.set(None);
        spawn_local(async move {
            let request = object(&[("packId", JsValue::from_str(&pack_id))]);
            match invoke::<String>("pack_manifest", object(&[("request", request)])).await {
                Ok(text) if preview_id.get_untracked().as_ref() == Some(&pack_id) => preview.set(text),
                Ok(_) => {},
                Err(message) => {
                    preview.set(String::new());
                    error.set(Some(message));
                }
            }
        });
    });

    let load_snapshot = Callback::new(move |()| {
        spawn_local(async move {
            match invoke::<Snapshot>("snapshot", JsValue::NULL).await {
                Ok(value) => snapshot.set(Some(value)),
                Err(message) => {
                    loaded.set(true);
                    error.set(Some(message));
                }
            }
        });
    });

    // 使用外壳同一份快照，切换 Steam 账号时绑定与就绪状态一起更新。
    Effect::new(move |_| {
        let Some(value) = snapshot.get() else { return };
        let preferred = preview_id
            .get_untracked()
            .filter(|id| value.packs.iter().any(|pack| &pack.id == id))
            .or(value.active_pack_id)
            .or_else(|| value.packs.first().map(|pack| pack.id.clone()));
        packs.set(value.packs);
        loaded.set(true);
        if let Some(pack_id) = preferred {
            on_preview.run(pack_id);
        } else {
            preview_id.set(None);
            preview.set(String::new());
        }
    });

    view! {
        <div class="page-head">
            <div>
                <h2>"整合包"</h2>
                <p>"磁盘上的整合包：清单在 packs/<id>/pack.toml，Mod 按内容寻址存在本地库。"</p>
            </div>
            <div class="tools">
                <button class="ts-button quiet" on:click=move |_| load_snapshot.run(())>
                    "刷新"
                </button>
            </div>
        </div>
        {move || {
            error
                .get()
                .map(|text| {
                    view! {
                        <p class="notice" data-tone="bad" role="status">
                            <b>"读不出整合包"</b>
                            {text}
                        </p>
                    }
                })
        }}
        {move || {
            (loaded.get() && packs.get().is_empty()).then(|| {
                view! {
                    <p class="notice" data-tone="warn">
                        <b>"还没有整合包"</b>
                        "可以在「分享与安装」粘贴分享码，或将已有清单放入数据目录的 packs/<id>/pack.toml 后重启。"
                    </p>
                }
            })
        }}
        {move || {
            (!packs.get().is_empty()).then(|| {
                view! {
                    <div class="table-wrap">
                        <table>
                            <thead>
                                <tr>
                                    <th scope="col">"整合包"</th>
                                    <th scope="col">"就绪"</th>
                                    <th scope="col">"Mod"</th>
                                    <th scope="col">"缺几个"</th>
                                    <th scope="col">"绑定的存档"</th>
                                    <th scope="col"><span class="sr-only">"操作"</span></th>
                                </tr>
                            </thead>
                            <tbody>
                                <For
                                    each=move || packs.get()
                                    key=|pack: &PackSummary| (
                                        pack.id.clone(),
                                        pack.name.clone(),
                                        pack.enabled_count,
                                        pack.mod_count,
                                        pack.missing_count,
                                        pack.bound_save.clone(),
                                        readiness_badge(pack.readiness),
                                    )
                                    let:pack
                                >
                                    {{
                                        let id = pack.id.clone();
                                        let target = id.clone();
                                        let active = id.clone();
                                        let current = Memo::new(move |_| selected.get().as_ref() == Some(&active));
                                        let (label, tone) = readiness_badge(pack.readiness);
                                        let bound = pack.bound_save.clone().unwrap_or_else(|| "未绑定".to_owned());
                                        view! {
                                            <tr>
                                                <th scope="row" data-label="整合包">
                                                    <div class="cell-stack">
                                                        <span class="mod-name">{pack.name.clone()}</span>
                                                        <small>
                                                            <span class="mono">{pack.id.clone()}</span>
                                                            {format!(" · v{}", pack.version)}
                                                        </small>
                                                    </div>
                                                </th>
                                                <td data-label="就绪">
                                                    <span class="tag" data-tone=tone>{label}</span>
                                                </td>
                                                <td class="num" data-label="Mod">
                                                    {format!("{} / {}", pack.enabled_count, pack.mod_count)}
                                                </td>
                                                <td class="num" data-label="缺几个">{pack.missing_count}</td>
                                                <td data-label="绑定的存档">{bound}</td>
                                                <td data-label="">
                                                    <div class="row-actions">
                                                        <button
                                                            class="ts-button quiet small"
                                                            on:click=move |_| on_preview.run(id.clone())
                                                        >
                                                            "预览 pack.toml"
                                                        </button>
                                                        <button class="ts-button quiet small" disabled=move || current.get()
                                                            on:click=move |_| {
                                                                on_select.run(target.clone());
                                                                on_preview.run(target.clone());
                                                            }>
                                                            {move || if current.get() { "已选中" } else { "使用此包" }}
                                                        </button>
                                                    </div>
                                                </td>
                                            </tr>
                                        }
                                    }}
                                </For>
                            </tbody>
                        </table>
                    </div>
                }
            })
        }}
        <section class="panel">
            <h2>"清单 pack.toml"</h2>
            <p class="hint">
                {move || {
                    preview_id
                        .get()
                        .and_then(|id| packs.get().into_iter().find(|pack| pack.id == id))
                        .map(|pack| format!("只读预览 · 「{}」 · 字段顺序与后端一致", pack.name))
                        .unwrap_or_else(|| "选一个整合包预览它的清单。".to_owned())
                }}
            </p>
            <textarea
                readonly=true
                rows="18"
                aria-label="pack.toml 只读预览"
                prop:value=move || preview.get()
            ></textarea>
        </section>
    }
}
