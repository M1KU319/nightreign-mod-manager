//! 分享与安装页：生成分享码并复制、粘贴分享码解析计划、手动导入、开始安装、看进度和完成后校验。
//!
//! 手动导入不需要 API key。只有宿主明确支持下载时，才显示浏览器接管操作。

use leptos::{prelude::*, task::spawn_local};
use nightferry_contract::{
    AppEvent, ImportResult, InstallMode, InstallPlan, JobHandle, PackSummary, PlanAction, Readiness, ShareCode,
    Snapshot, VerificationReport,
};
use wasm_bindgen::JsValue;

use super::{navigation::icon, target_value, ShareIntent};
use crate::ipc::{self, invoke, object};

const EVENT_NAME: &str = "nightferry://event";

#[derive(Clone, PartialEq)]
struct ProgressView {
    completed: u64,
    total: Option<u64>,
    message: String,
}

fn mode_label(mode: InstallMode) -> &'static str {
    match mode {
        InstallMode::Premium => "N 网 Premium",
        InstallMode::Free => "免费账号",
        InstallMode::Offline => "未授权",
    }
}

fn mode_note(can_download: bool) -> &'static str {
    if can_download {
        "可以在浏览器中选择由管理器下载，也可以自己下载后导入。"
    } else {
        "从来源页下载需要的模组，再把原文件拖进窗口。手动导入无需授权。"
    }
}

fn action_label(action: PlanAction) -> &'static str {
    match action {
        PlanAction::Present => "本地已有",
        PlanAction::Download => "自动下载",
        PlanAction::ManualDownload => "手动下载",
        PlanAction::BundleMissing => "缺随包文件",
        PlanAction::Unverified => "未声明哈希",
    }
}

fn action_tone(action: PlanAction) -> &'static str {
    match action {
        PlanAction::Present => "ok",
        PlanAction::Download | PlanAction::ManualDownload => "mod",
        PlanAction::BundleMissing => "bad",
        PlanAction::Unverified => "warn",
    }
}

fn readiness_label(readiness: Readiness) -> &'static str {
    match readiness {
        Readiness::Ready => "可以出发",
        Readiness::Attention => "可以出发，但有几项要留意",
        Readiness::Blocked => "现在不能出发",
    }
}

fn readiness_tone(readiness: Readiness) -> &'static str {
    match readiness {
        Readiness::Ready => "ok",
        Readiness::Attention => "warn",
        Readiness::Blocked => "bad",
    }
}

fn severity_attr(severity: nightferry_contract::Severity) -> &'static str {
    match severity {
        nightferry_contract::Severity::Blocker => "blocker",
        nightferry_contract::Severity::Warning => "warning",
        nightferry_contract::Severity::Note => "note",
    }
}

fn shorten(text: &str) -> String {
    let limit = 64;
    if text.chars().count() <= limit {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(limit).collect::<String>())
    }
}

/// 读取 textarea / input 的当前值；界面没有启用 HtmlTextAreaElement，用反射取值。
fn field_value(event: &web_sys::Event) -> String {
    event
        .target()
        .and_then(|target| js_sys::Reflect::get(&target, &JsValue::from_str("value")).ok())
        .and_then(|value| value.as_string())
        .unwrap_or_default()
}

#[component]
pub(super) fn Share(page: super::Page, intent: ShareIntent, selected: RwSignal<Option<String>>, importer: super::local::Importer) -> impl IntoView {
    let packs = RwSignal::new(Vec::<PackSummary>::new());
    let pack_id = RwSignal::new(String::new());
    let share = RwSignal::new(None::<ShareCode>);
    let paste = RwSignal::new(String::new());
    let plan = RwSignal::new(None::<InstallPlan>);
    let plan_code = RwSignal::new(String::new());
    let job = RwSignal::new(None::<JobHandle>);
    let running = RwSignal::new(false);
    let progress = RwSignal::new(None::<ProgressView>);
    let finished = RwSignal::new(None::<(bool, String)>);
    let report = RwSignal::new(None::<VerificationReport>);
    let nxm_link = RwSignal::new(None::<String>);
    let import_result = RwSignal::new(None::<ImportResult>);
    let importing = RwSignal::new(false);
    let key_present = RwSignal::new(None::<bool>);
    let key_input = RwSignal::new(String::new());
    let message = RwSignal::new(None::<String>);

    let focus = RwSignal::new("send");
    let preview = RwSignal::new(None::<nightferry_contract::PackDetail>);
    let request_id = RwSignal::new(0u64);

    Effect::new(move |_| {
        if let Some((action, selected)) = intent.get() {
            focus.set(action);
            if action == "send" && let Some(id) = selected {
                pack_id.set(id);
            }
        }
    });
    Effect::new(move |_| {
        let id = pack_id.get();
        let active = page.get() == "share";
        packs.track();
        if !active || id.is_empty() { return; }
        preview.set(None);
        share.set(None);
        spawn_local(async move {
            let req = object(&[("packId", JsValue::from_str(&id))]);
            let value = invoke("pack_detail", object(&[("request",req)])).await;
            if pack_id.get_untracked() == id {
                if let Ok(detail) = value { preview.set(Some(detail)); }
            }
        });
    });

    // 取一次快照：整合包下拉框和 N 网 key 状态。
    let load_snapshot = move || {
        spawn_local(async move {
            match invoke::<Snapshot>("snapshot", JsValue::NULL).await {
                Ok(value) => {
                    if pack_id.get_untracked().is_empty() {
                        if let Some(first) = value.packs.first() {
                            pack_id.set(first.id.clone());
                        }
                    }
                    key_present.set(Some(value.environment.nexus.api_key_present));
                    packs.set(value.packs);
                }
                Err(error) => message.set(Some(error)),
            }
        });
    };

    // 用分享码解析计划。reset 为真时连同上一轮的进度和结果一起清掉。
    let plan_from_code = move |code: String, reset: bool| {
        if code.trim().is_empty() {
            return;
        }
        let token = request_id.get_untracked() + 1;
        request_id.set(token);
        spawn_local(async move {
            let request = object(&[("code", JsValue::from_str(&code))]);
            let result = invoke::<InstallPlan>("plan_install", object(&[("request", request)])).await;
            if request_id.get_untracked() != token || plan_code.get_untracked() != code { return; }
            match result {
                Ok(value) => {
                    plan.set(Some(value));
                    if reset {
                        progress.set(None);
                        finished.set(None);
                        report.set(None);
                        nxm_link.set(None);
                        import_result.set(None);
                        message.set(None);
                    }
                }
                Err(error) => {
                    if reset {
                        plan.set(None);
                        plan_code.set(String::new());
                    }
                    message.set(Some(error));
                }
            }
        });
    };

    // 手动导入：把用户选中的文件交给宿主，按当前计划核对并入库，然后重新解析计划。
    let import_paths = move |paths: Vec<String>| {
        let Some(current) = plan.get_untracked() else {
            importer.show("local", paths);
            return;
        };
        if paths.is_empty() || running.get_untracked() || importing.get_untracked() {
            return;
        }
        spawn_local(async move {
            let request = object(&[
                ("planId", JsValue::from_str(&current.plan_id)),
                ("paths", ipc::string_array(&paths)),
            ]);
            importing.set(true);
            message.set(None);
            match invoke::<ImportResult>("import_files", object(&[("request", request)])).await {
                Ok(value) => {
                    import_result.set(Some(value));
                    // 库变了：重新解析一次，逐项状态才是最新的。
                    plan_from_code(plan_code.get_untracked(), false);
                }
                Err(error) => message.set(Some(error)),
            }
            importing.set(false);
        });
    };

    let pick = move |_| {
        spawn_local(async move {
            match ipc::pick_files().await {
                Ok(paths) => import_paths(paths),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let open_pages = move |_| {
        let Some(current) = plan.get_untracked() else {
            return;
        };
        spawn_local(async move {
            let request = object(&[("planId", JsValue::from_str(&current.plan_id))]);
            match invoke::<u32>("open_plan_pages", object(&[("request", request)])).await {
                Ok(opened) => message.set(Some(if opened == 0 {
                    "这份计划没有需要打开的文件页".to_owned()
                } else {
                    format!("已在浏览器打开 {opened} 个文件页；下载后把文件拖进窗口或点“选择文件…”导入")
                })),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    // key 只交给宿主保存，不记进任何日志；保存后模式可能变（离线 ↔ 免费账号），重新解析一次。
    let save_key = move |_| {
        let key = key_input.get_untracked();
        if key.trim().is_empty() {
            message.set(Some("先粘贴 N 网 API key".to_owned()));
            return;
        }
        spawn_local(async move {
            let request = object(&[("apiKey", JsValue::from_str(&key))]);
            match invoke::<Snapshot>("set_nexus_key", object(&[("request", request)])).await {
                Ok(value) => {
                    key_present.set(Some(value.environment.nexus.api_key_present));
                    key_input.set(String::new());
                    message.set(Some("N 网 API key 已保存在本机".to_owned()));
                    plan_from_code(plan_code.get_untracked(), false);
                }
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let clear_key = move |_| {
        spawn_local(async move {
            let request = object(&[("apiKey", JsValue::from_str(""))]);
            match invoke::<Snapshot>("set_nexus_key", object(&[("request", request)])).await {
                Ok(value) => {
                    key_present.set(Some(value.environment.nexus.api_key_present));
                    message.set(Some("已清除本机保存的 N 网 API key".to_owned()));
                    plan_from_code(plan_code.get_untracked(), false);
                }
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let generate = move |_| {
        let id = pack_id.get_untracked();
        if id.is_empty() {
            message.set(Some("先选一个整合包".to_owned()));
            return;
        }
        spawn_local(async move {
            let request = object(&[("packId", JsValue::from_str(&id))]);
            match invoke::<ShareCode>("share_code", object(&[("request", request)])).await {
                Ok(value) => {
                    if pack_id.get_untracked() != id { return; }
                    share.set(Some(value));
                    message.set(Some("已生成分享码，可以复制或直接粘贴给好友".to_owned()));
                }
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let copy = move |_| {
        let Some(value) = share.get_untracked() else {
            return;
        };
        spawn_local(async move {
            let hint = if ipc::copy_text(&value.code).await.is_ok() {
                "分享码已复制到剪贴板"
            } else {
                "无法访问剪贴板，请手动选中分享码复制"
            };
            message.set(Some(hint.to_owned()));
        });
    };

    let parse = move |_| {
        let text = paste.get_untracked();
        if text.trim().is_empty() {
            message.set(Some("先粘贴分享码".to_owned()));
            return;
        }
        plan_code.set(text.clone());
        plan_from_code(text, true);
    };

    let start = move |_| {
        let Some(current) = plan.get_untracked() else {
            return;
        };
        if !current.blockers.is_empty() {
            return;
        }
        spawn_local(async move {
            let request = object(&[("planId", JsValue::from_str(&current.plan_id))]);
            running.set(true);
            progress.set(Some(ProgressView {
                completed: 0,
                total: None,
                message: "正在开始安装…".to_owned(),
            }));
            finished.set(None);
            report.set(None);
            nxm_link.set(None);
            message.set(None);
            match invoke::<JobHandle>("start_install", object(&[("request", request)])).await {
                Ok(handle) => {
                    if running.get_untracked() {
                        job.set(Some(handle));
                    }
                }
                Err(error) => {
                    running.set(false);
                    progress.set(None);
                    message.set(Some(error));
                }
            }
        });
    };

    let cancel = move |_| {
        let Some(handle) = job.get_untracked() else {
            return;
        };
        spawn_local(async move {
            let request = object(&[("jobId", JsValue::from_str(&handle.job_id))]);
            match invoke::<()>("cancel_job", object(&[("request", request)])).await {
                Ok(()) => message.set(Some("正在取消安装任务…".to_owned())),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    Effect::new(move |_| {
        load_snapshot();
        spawn_local(async move {
            let _ = ipc::listen(EVENT_NAME, move |text| {
                let Ok(event) = serde_json::from_str::<AppEvent>(&text) else {
                    return;
                };
                match event {
                    AppEvent::JobProgress {
                        job_id,
                        completed,
                        total,
                        message,
                        phase,
                    } if phase != "local-scan" => {
                        let current = job.get_untracked().map(|handle| handle.job_id);
                        if running.get_untracked() && current.as_deref().is_none_or(|id| id == job_id) {
                            progress.set(Some(ProgressView {
                                completed,
                                total,
                                message,
                            }));
                        }
                    }
                    AppEvent::JobFinished { job_id, ok, message } => {
                        let current = job.get_untracked().map(|handle| handle.job_id);
                        if current.as_deref().is_none_or(|id| id == job_id) {
                            running.set(false);
                            let text = message.unwrap_or_else(|| {
                                if ok {
                                    "安装完成".to_owned()
                                } else {
                                    "安装失败".to_owned()
                                }
                            });
                            finished.set(Some((ok, text)));
                            job.set(None);
                            plan_from_code(plan_code.get_untracked(), false);
                        }
                    }
                    AppEvent::InstallVerified { job_id, report: value } => {
                        let current = job.get_untracked().map(|handle| handle.job_id);
                        if current.as_deref().is_none_or(|id| id == job_id) {
                            report.set(Some(value));
                        }
                    }
                    AppEvent::NxmReceived { link } => {
                        nxm_link.set(Some(link.split(['?', '#']).next().unwrap_or_default().to_owned()));
                    }
                    AppEvent::FilesDropped { paths } => {
                        // 只有正在等待补文件的分享码计划接管拖放。普通导入不依赖分享码。
                        let waiting = page.get_untracked() == "share" && !importer.is_open()
                            && plan.with_untracked(|p| p.as_ref().is_some_and(|p| p.blockers.is_empty()
                                && p.items.iter().any(|i| i.action == PlanAction::ManualDownload)));
                        if waiting { import_paths(paths); } else { importer.show("local", paths); }
                    }
                    // key 或库变了（宿主通知）：重新取一次快照。
                    AppEvent::StateChanged { .. } => load_snapshot(),
                    _ => {}
                }
            })
            .await;
        });
    });

    view! {
        <div class="page-head">
            <div>
                <h1>"分享与安装"</h1>
                <p>"有分享码就粘贴安装，下载好的文件可以直接导入。"</p>
            </div>
            <button class="btn primary" id="share-local-import" on:click=move |_| importer.show("local", vec![])>{icon("folder",18)}"导入本地模组"</button>
        </div>
        {move || message.get().map(|text| view! { <p class="flash" role="status">{text}</p> })}
        <div class="share-grid exchange" data-intent=move || focus.get()>
            <section class="panel send-panel">
                <header><h2>{icon("share",20)}"分享模组"</h2></header>
                <label class="field">
                    <span>"整合包"</span>
                    <select id="share-pack" on:change=move |event| pack_id.set(target_value(&event))>
                        <For each=move || packs.get() key=|pack: &PackSummary| (pack.id.clone(), pack.name.clone()) let:pack>
                            {{
                                let id = pack.id.clone();
                                let name = pack.name.clone();
                                let selected_id = id.clone();
                                view! {
                                    <option value=id selected=move || pack_id.get() == selected_id>
                                        {name}
                                    </option>
                                }
                            }}
                        </For>
                    </select>
                </label>
                {move || preview.get().map(|d| view! {
                    <ul class="sent-mods">
                        {d.mods.into_iter().map(|item| view! {
                            <li>{icon("cube",17)}<b>{item.name}</b><small>{item.version.unwrap_or_default()}</small>
                                <span class:green=item.enabled>{if item.enabled { "已启用" } else { "已关闭" }}</span>
                            </li>
                        }).collect_view()}
                    </ul>
                })}
                {move || packs.with(Vec::is_empty).then(|| view! { <p>"还没有可以分享的整合包。"</p> })}
                <p class="hint">"分享码包含模组清单、开关和加载顺序，不含模组文件与存档。"</p>
                {move || preview.with(|p| p.as_ref().is_some_and(|d| d.mods.iter().any(|m| m.source==nightferry_contract::ModSourceKind::Bundled)))
                    .then(|| view! { <p class="hint amber-text">"这个包有本地文件，好友需要另行取得这些文件。"</p> })}
                <div class="row">
                    <button class="ts-button" id="share-generate" disabled=move || pack_id.get().is_empty() on:click=generate>"生成分享码"</button>
                    <button
                        class="ts-button quiet"
                        id="share-copy"
                        disabled=move || share.get().is_none()
                        on:click=copy
                    >
                        "复制"
                    </button>
                </div>
                {move || share.get().map(|value| view! {
                    <label class="field">
                        <span>{format!("分享码（{} 字符）", value.length)}</span>
                        <textarea id="share-code" rows="4" readonly prop:value=value.code.clone()></textarea>
                    </label>
                })}
            </section>
            <section class="panel receive-panel">
                <header><h2>{icon("install",20)}"安装模组"</h2></header>
                <label class="field">
                    <span>"分享码"</span>
                    <textarea
                        id="share-input"
                        rows="4"
                        placeholder="NF1.…"
                        prop:value=move || paste.get()
                        disabled=move || running.get() || importing.get()
                        on:input=move |event| {
                            paste.set(field_value(&event));
                            plan_code.set(String::new());
                            plan.set(None);
                            progress.set(None);
                            report.set(None);
                            import_result.set(None);
                            finished.set(None);
                            message.set(None);
                        }
                    ></textarea>
                </label>
                <div class="row">
                    <button class="ts-button" id="share-plan" disabled=move || running.get() || importing.get() on:click=parse>"解析安装计划"</button>
                </div>
                {move || nxm_link.get().map(|link| view! {
                    <p class="notice" id="share-nxm" data-tone="warn">
                        <b>"收到 nxm 链接"</b>
                        {format!("已交回宿主：{}", shorten(&link))}
                    </p>
                })}
                <ol class="how-to">
                    <li><b>"核对模组"</b><small>"检查来源和版本，已有的文件可以跳过。"</small></li>
                    <li><b>"补齐文件"</b><small>"从来源页下载，再导入管理器核对文件。"</small></li>
                    <li><b>"安装整合包"</b><small>"安装后到存档页绑定副本。"</small></li>
                </ol>
            </section>
        </div>
        {move || plan.get().map(|current| {
            let blocked = !current.blockers.is_empty();
            let items = current.items.clone();
            let blockers = current.blockers.clone();
            let needs_files = items
                .iter()
                .any(|item| item.action == PlanAction::ManualDownload);
            let premium_manual = current.can_download && current.mode == InstallMode::Premium
                && items.iter().any(|item| item.action == PlanAction::ManualDownload);
            let title = format!("安装计划：{} v{}", current.pack_name, current.pack_version);
            let plan_id = current.plan_id.clone();
            let mode = current.mode;
            // 没有 key 时由本程序接管下载不可用：不给“开始安装”和“取消”。
            let can_start = !blocked && mode != InstallMode::Offline && key_present.get() == Some(true)
                && (!needs_files || current.can_download);
            let can_save = !blocked && !needs_files && !current.installed;
            let stored = current.installed && !needs_files && !blocked;
            let pack = current.pack_id.clone();
            let start = start.clone();
            let cancel = cancel.clone();
            let open_pages = open_pages.clone();
            let pick = pick.clone();
            view! {
                <div class="panel" id="share-plan-panel">
                    <div class="row">
                        <h2>{title}</h2>
                        <span class="tag" data-tone="mod">{mode_label(mode)}</span>
                    </div>
                    {(needs_files && !blocked).then(|| view! { <p class="hint">{mode_note(current.can_download)}</p> })}
                    {premium_manual.then(|| view! {
                        <p class="notice" data-tone="warn" id="share-premium-note">
                            <b>"自动下载还没接入"</b>
                            "请在浏览器中逐个选择文件，或下载后手动导入。"
                        </p>
                    })}
                    <div class="plan-wrap">
                        <h3>"逐项"</h3>
                        <ul class="plan" id="share-plan-items">
                            {items.into_iter().map(|item| view! {
                                <li>
                                    <span class="mod-name">{item.name}</span>
                                    <span class="tag" data-tone=action_tone(item.action)>{action_label(item.action)}</span>
                                    <span class="detail">{item.detail}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                    </div>
                    {(!blockers.is_empty()).then(|| view! {
                        <ul class="issues" id="share-plan-blockers">
                            {blockers.into_iter().map(|issue| view! {
                                <li data-severity=severity_attr(issue.severity)>
                                    <b>{issue.message}</b>
                                    {issue.hint.map(|hint| view! { <span class="hint">{hint}</span> })}
                                </li>
                            }).collect_view()}
                        </ul>
                    })}
                    {(needs_files && !blocked).then(|| view! {
                        <div class="plan-wrap" id="share-manual">
                            <h3>"手动下载与导入"</h3>
                            <p class="hint">"请保留下载的原文件。管理器会按 SHA-256 核对，匹配后复制到本地库。"</p>
                            <div class="row">
                                <button
                                    class="ts-button quiet"
                                    id="share-open-pages"
                                    on:click=move |_| open_pages(())
                                >
                                    "全部打开文件页"
                                </button>
                                <button
                                    class="ts-button quiet"
                                    id="share-pick-files"
                                    disabled=move || importing.get()
                                    on:click=move |_| pick(())
                                >
                                    {move || if importing.get() { "导入中…" } else { "选择文件…" }}
                                </button>
                                <span class="hint" id="share-dropzone">"也可以把文件直接拖进窗口。全部核对通过后自动保存新整合包。"</span>
                            </div>
                        </div>
                    })}
                    {move || import_result.get().map(|result| {
                        let imported = result.imported;
                        let unmatched = result.unmatched;
                        let failed = result.failed;
                        let still_missing = result.still_missing;
                        let clean = unmatched.is_empty() && failed.is_empty();
                        view! {
                            <div class="notice" id="share-import-result" data-tone=if clean { "ok" } else { "warn" }>
                                <b>"导入结果"</b>
                                <span>{format!("已入库 {} 项", imported.len())}</span>
                                {(!imported.is_empty()).then(|| view! { <span>{format!("：{}", imported.join("、"))}</span> })}
                                {(!unmatched.is_empty()).then(|| view! { <span>{format!("哈希对不上清单：{}", unmatched.join("、"))}</span> })}
                                {(!failed.is_empty()).then(|| view! { <span>{format!("读不了或入不了库：{}", failed.join("；"))}</span> })}
                                {(!still_missing.is_empty()).then(|| view! { <span>{format!("还缺：{}", still_missing.join("、"))}</span> })}
                            </div>
                        }
                    })}
                    {stored.then(|| view! {
                        <div class="row">
                            <span class="tag" id="share-installed" data-tone="ok">"整合包已保存"</span>
                            <button class="btn outline" id="share-use" on:click=move |_| {
                                selected.set(Some(pack.clone()));
                                page.set("launch");
                            }>"在首页使用"</button>
                        </div>
                    })}
                    {(can_start || can_save).then(|| view! {
                        <div class="row">
                            <button
                                class="ts-button"
                                id="share-start"
                                disabled=move || blocked || running.get() || importing.get()
                                on:click=move |_| start(())
                            >
                                {if can_save { "安装整合包" } else if stored { "重新校验" } else { "开始安装" }}
                            </button>
                            <button
                                class="ts-button quiet"
                                id="share-cancel"
                                disabled=move || !running.get() || job.get().is_none()
                                on:click=move |_| cancel(())
                            >
                                "取消"
                            </button>
                            <span class="hint mono">{format!("计划 {plan_id}")}</span>
                        </div>
                    })}
                    {(!can_start && needs_files && !blocked).then(|| view! {
                        <p class="hint" id="share-offline-note">
                            "此版本不接管浏览器下载。手动导入后，核对成功的文件会标记为“本地已有”。"
                        </p>
                    })}
                </div>
            }
        })}
        {move || progress.get().map(|view| {
            let percent = match view.total {
                Some(total) if total > 0 => {
                    ((view.completed.min(total) as f64 / total as f64) * 100.0).round() as i64
                }
                _ => {
                    if view.completed > 0 {
                        100
                    } else {
                        0
                    }
                }
            };
            let total_text = view.total.map(|total| total.to_string()).unwrap_or_else(|| "?".to_owned());
            view! {
                <div class="panel" id="share-progress">
                    <h2>"安装进度"</h2>
                    <div
                        class="progress"
                        role="progressbar"
                        aria-valuenow=percent.to_string()
                        aria-valuemin="0"
                        aria-valuemax="100"
                    >
                        <i style=format!("--value: {percent}%")></i>
                    </div>
                    <p class="hint">{format!("{}/{} · {}", view.completed, total_text, view.message)}</p>
                </div>
            }
        })}
        {move || finished.get().map(|(ok, text)| view! {
            <p class="notice" id="share-finished" data-tone=if ok { "ok" } else { "bad" }>
                <b>{if ok { "任务结束" } else { "任务未完成" }}</b>
                {text}
            </p>
        })}
        {move || report.get().map(|value| {
            let readiness = value.readiness;
            let issues = value.issues.clone();
            view! {
                <div class="panel" id="share-verify">
                    <div class="row">
                        <h2>"一致性校验"</h2>
                        <span class="tag" data-tone=readiness_tone(readiness)>{readiness_label(readiness)}</span>
                    </div>
                    {if issues.is_empty() {
                        view! { <p class="hint">"没有发现问题，可以出发。"</p> }.into_any()
                    } else {
                        view! {
                            <ul class="issues">
                                {issues.into_iter().map(|issue| view! {
                                    <li data-severity=severity_attr(issue.severity)>
                                        <b>{issue.message}</b>
                                        {issue.hint.map(|hint| view! { <span class="hint">{hint}</span> })}
                                    </li>
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </div>
            }
        })}
        <details class="panel" id="share-account">
            <summary>"Nexus Mods 账号（可选）"</summary>
            <div class="row">
                {move || {
                    let (tone, label) = match key_present.get() {
                        Some(true) => ("ok", "已保存 key"),
                        Some(false) => ("warn", "未授权"),
                        None => ("warn", "读取中"),
                    };
                    view! { <span class="tag" id="share-key-state" data-tone=tone>{label}</span> }
                }}
            </div>
            <p>"手动导入无需授权。保存 API key 后会显示浏览入口。"</p>
            <label class="field">
                <span>"N 网 API key"</span>
                <input
                    id="share-key-input"
                    type="password"
                    autocomplete="off"
                    placeholder="粘贴你在 N 网账号设置里生成的 API key"
                    prop:value=move || key_input.get()
                    on:input=move |event| key_input.set(field_value(&event))
                />
            </label>
            <div class="row">
                <button
                    class="ts-button"
                    id="share-key-save"
                    disabled=move || key_input.get().trim().is_empty()
                    on:click=save_key
                >
                    "保存"
                </button>
                <button
                    class="ts-button quiet"
                    id="share-key-clear"
                    disabled=move || key_present.get() != Some(true)
                    on:click=clear_key
                >
                    "清除"
                </button>
                <span class="hint">"key 只存在本机数据目录，不写进日志，也不进分享码。"</span>
            </div>
            <p class="hint">"当前版本的 API key 只用于浏览榜单。请勿将密钥发给其他人。"</p>
        </details>
    }
}
