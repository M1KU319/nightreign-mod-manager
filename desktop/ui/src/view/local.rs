//! 本地文件从任一页面进入同一个确认窗口。扫描、选择和真正安装彼此分离。
use std::collections::BTreeSet;

use leptos::{html, prelude::*, task::spawn_local};
use nightferry_contract::{
    CancelLocalScanRequest, InstallLocalModsRequest, LocalChange, LocalInstallResult, LocalPreview, ModKind,
    ScanLocalModsRequest, Snapshot,
};
use serde::{Serialize, de::DeserializeOwned};

use super::{format_bytes, navigation::icon, target_checked, target_value};
use crate::ipc::{self, object};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Import,
    New,
    Update,
}
type Trigger = Option<(Mode, Vec<String>)>;

#[derive(Clone, Copy)]
pub(super) struct Importer {
    trigger: RwSignal<Trigger>,
    pub progress: RwSignal<Option<(String, String)>>,
}

impl Importer {
    pub fn new() -> Self {
        Self {
            trigger: RwSignal::new(None),
            progress: RwSignal::new(None),
        }
    }
    pub fn is_open(self) -> bool {
        self.trigger.with_untracked(Option::is_some)
    }
    pub fn show(self, action: &str, paths: Vec<String>) {
        let update = match action {
            "update" => Mode::Update,
            "new" => Mode::New,
            _ => Mode::Import,
        };
        let update = self
            .trigger
            .with_untracked(|t| t.as_ref().map_or(update, |v| v.0));
        self.trigger.set(Some((update, paths)));
    }
}

async fn call<T: DeserializeOwned>(name: &str, request: &impl Serialize) -> Result<T, String> {
    let json = serde_json::to_string(request).map_err(|e| e.to_string())?;
    let value = js_sys::JSON::parse(&json).map_err(|_| "无法生成导入请求".to_owned())?;
    ipc::invoke(name, object(&[("request", value)])).await
}

fn cancel(id: Option<String>) {
    if let Some(scan_id) = id {
        spawn_local(async move {
            let _ = call::<()>("cancel_local_import", &CancelLocalScanRequest { scan_id }).await;
        });
    }
}

#[component]
pub(super) fn LocalImport(
    importer: Importer,
    snapshot: RwSignal<Option<Snapshot>>,
    selected: RwSignal<Option<String>>,
    exchange: Callback<&'static str>,
    installed: Callback<LocalInstallResult>,
) -> impl IntoView {
    let dialog = NodeRef::<html::Dialog>::new();
    let active = RwSignal::new(None::<String>);
    let counter = RwSignal::new(0u32);
    let error = RwSignal::new(None::<String>);
    let preview = RwSignal::new(None::<LocalPreview>);
    let saving = RwSignal::new(false);
    let choosing = RwSignal::new(false);
    let mode = RwSignal::new(Mode::Import);
    let scanning = move || active.with(Option::is_some) && preview.with(Option::is_none) && !saving.get();
    let reset = move || {
        cancel(active.get_untracked());
        active.set(None);
        preview.set(None);
        importer.progress.set(None);
        error.set(None);
    };
    let close = move || {
        if saving.get_untracked() {
            return;
        }
        reset();
        importer.trigger.set(None);
        if let Some(node) = dialog.get_untracked()
            && node.open()
        {
            node.close();
        }
    };
    let scan = Callback::new(move |(paths, previous_pack_id): (Vec<String>, Option<String>)| {
        if saving.get_untracked() || (paths.is_empty() && previous_pack_id.is_none()) {
            return;
        }
        reset();
        counter.update(|n| *n += 1);
        let id = format!("local-{}-{}", js_sys::Date::now() as u64, counter.get_untracked());
        active.set(Some(id.clone()));
        spawn_local(async move {
            let request = ScanLocalModsRequest {
                scan_id: id.clone(),
                paths,
                previous_pack_id,
            };
            let response = call::<LocalPreview>("scan_local_mods", &request).await;
            if active.get_untracked().as_ref() != Some(&id) {
                return;
            }
            match response {
                Ok(result) => preview.set(Some(result)),
                Err(reason) => {
                    active.set(None);
                    error.set(Some(reason));
                }
            }
        });
    });
    Effect::new(move |_| {
        let Some((update, paths)) = importer.trigger.get() else {
            return;
        };
        let Some(node) = dialog.get() else {
            return;
        };
        if !node.open() {
            reset();
            mode.set(update);
            let _ = node.show_modal();
        }
        if !paths.is_empty() {
            scan.run((paths, None));
        }
    });
    let pick = move |folder: bool| {
        if choosing.get_untracked() {
            return;
        }
        choosing.set(true);
        spawn_local(async move {
            let paths = ipc::pick_paths(folder).await;
            choosing.set(false);
            if !importer.is_open() {
                return;
            }
            match paths {
                Ok(paths) => scan.run((paths, None)),
                Err(reason) => error.set(Some(reason)),
            }
        });
    };
    let install = Callback::new(move |request: InstallLocalModsRequest| {
        if saving.get_untracked() {
            return;
        }
        saving.set(true);
        error.set(None);
        spawn_local(async move {
            let result = call::<LocalInstallResult>("install_local_mods", &request).await;
            saving.set(false);
            match result {
                Ok(result) => {
                    active.set(None);
                    close();
                    installed.run(result);
                }
                Err(reason) => {
                    // 写盘失败时宿主可能已销毁临时目录，不能再用旧序号重试。
                    reset();
                    error.set(Some(reason));
                }
            }
        });
    });
    view! {
        <dialog node_ref=dialog class="local-dialog" id="local-import" aria-labelledby="local-title"
            on:cancel=move |ev:web_sys::Event| {ev.prevent_default(); close();}>
            <header>
                <div class="local-heading">
                    <span class="local-emblem">{icon("layers",23)}</span>
                    <div><h2 id="local-title">{move || match mode.get() {Mode::Update=>"更新整合包", Mode::New=>"新建整合包", Mode::Import=>"导入本地模组"}}</h2>
                        <p>{move || if preview.with(Option::is_some) {"确认要导入的模组和目标整合包。"}
                            else if mode.get()==Mode::Update {"选择新版文件。原来的存档绑定、开关和顺序会保留。"}
                            else {"单个模组和整个整合包都可以导入，无需分享码。"}}</p>
                    </div>
                </div>
                <button class="icon-button" id="local-close" aria-label="关闭导入" disabled=move || saving.get() on:click=move |_|close()>{icon("close",19)}</button>
            </header>
            {move || error.get().map(|reason| view!{<div role="alert" class="local-error">{icon("alert",18)}<span>{reason}</span></div>})}
            {move || (preview.with(Option::is_none) && !scanning()).then(||view!{
                {move || if mode.get()==Mode::Update {
                    let id=selected.get();
                    snapshot.with(|s| s.as_ref()?.packs.iter().find(|p|Some(&p.id)==id.as_ref())?.last_import.clone())
                        .map(|label|view!{
                            <button id="local-rescan" class="local-rescan" on:click=move |_|scan.run((vec![],selected.get_untracked()))>
                                {icon("exchange",21)}<span><b>"重新扫描上次的文件"</b><small>{label}</small></span>{icon("right",16)}
                            </button>
                        })
                }else{None}}
                <div class="local-drop">
                    {icon("folder",40)}
                    <h3>"拖入模组文件或文件夹"</h3>
                    <p>"支持 ZIP、7z、DLL、regulation.bin，可一次选择多个。"</p>
                    <div class="actions">
                        <button id="local-files" class="btn primary" disabled=move ||choosing.get() on:click=move |_|pick(false)>{icon("plus",17)}"选择文件"</button>
                        <button id="local-folder" class="btn outline" disabled=move ||choosing.get() on:click=move |_|pick(true)>{icon("folder",17)}"选择文件夹"</button>
                    </div>
                </div>
                <div class="local-help">
                    <p>"带有配置文件的模组请选整个文件夹。RAR 或分卷包请先解压。"</p>
                    <button class="text-button" id="local-code" on:click=move |_|{close();exchange.run("receive");}>"用分享码安装"{icon("right",14)}</button>
                </div>
            })}
            {move || scanning().then(||view!{
                <div class="local-drop" role="status" aria-live="polite">
                    <span class="local-scanning">{icon("search",32)}</span><h3>"正在识别模组"</h3>
                    <p>{move || importer.progress.get().filter(|p|Some(&p.0)==active.get().as_ref())
                        .map(|p|p.1).unwrap_or_else(||"正在读取文件，原件不会改动。".into())}</p>
                    <button class="btn outline" on:click=move |_|reset()>"取消扫描"</button>
                </div>
            })}
            {move || preview.get().map(|plan|view!{
                <Review plan=plan snapshot=snapshot selected=selected mode=mode.get_untracked()
                    saving=saving install=install back=Callback::new(move |_|reset()) />
            })}
        </dialog>
    }
}

type Picked = BTreeSet<usize>;

#[derive(Clone, Default, PartialEq)]
struct Totals {
    changes: usize,
    updates: usize,
    conflicts: usize,
    bytes: u64,
    dll: bool,
    duplicate: bool,
}

fn available(change: Option<&LocalChange>) -> bool {
    !change.is_some_and(|c| c.identical || c.blocked.is_some())
}

fn all_choices(plan: &LocalPreview, id: &str) -> Picked {
    let target = plan.targets.iter().find(|t| t.pack_id == id);
    let mut indices = Picked::new();
    for (i, item) in plan.items.iter().enumerate() {
        if available(target.and_then(|t| t.changes.get(i)))
            && !(item.kind == ModKind::Native
                && item
                    .overlaps
                    .iter()
                    .any(|o| indices.contains(&(o.index as usize))))
        {
            indices.insert(i);
        }
    }
    indices
}

#[component]
fn Review(
    plan: LocalPreview,
    snapshot: RwSignal<Option<Snapshot>>,
    selected: RwSignal<Option<String>>,
    mode: Mode,
    saving: RwSignal<bool>,
    install: Callback<InstallLocalModsRequest>,
    back: Callback<()>,
) -> impl IntoView {
    let count = plan.items.len();
    let current = selected.get_untracked().unwrap_or_default();
    let matching = plan
        .pack_id
        .as_ref()
        .filter(|id| plan.targets.iter().any(|t| &t.pack_id == *id));
    let initial = if mode == Mode::New {
        String::new()
    } else if mode == Mode::Update {
        current
    } else if let Some(id) = matching {
        id.clone()
    } else if plan.pack_id.is_some() {
        String::new()
    } else {
        current
    };
    let chosen = RwSignal::new(all_choices(&plan, &initial));
    let target = RwSignal::new(initial);
    let pack_name = RwSignal::new(plan.name.clone());
    let trusted = RwSignal::new(false);
    let confirmed = RwSignal::new(false);
    let plan = StoredValue::new(plan);
    let reset_checks = move || {
        trusted.set(false);
        confirmed.set(false);
    };
    let changes = Memo::new(move |_| {
        let id = target.get();
        plan.with_value(|p| {
            p.targets
                .iter()
                .find(|t| t.pack_id == id)
                .map(|t| t.changes.clone())
                .unwrap_or_default()
        })
    });
    let totals = Memo::new(move |_| {
        let choices = chosen.get();
        plan.with_value(|p| {
            changes.with(|items| {
                let mut totals = Totals::default();
                for &i in &choices {
                    let change = items.get(i);
                    if !available(change) {
                        continue;
                    }
                    let item = &p.items[i];
                    let overlap = item
                        .overlaps
                        .iter()
                        .any(|o| choices.contains(&(o.index as usize)));
                    if item.kind == ModKind::Native {
                        totals.dll = true;
                        totals.duplicate |= overlap;
                    }
                    if change.is_some_and(|c| c.replaces.is_some()) {
                        totals.updates += 1;
                    }
                    if overlap || change.is_some_and(|c| !c.conflicts.is_empty()) {
                        totals.conflicts += 1;
                    }
                    totals.bytes += item.bytes;
                    totals.changes += 1;
                }
                totals
            })
        })
    });
    let needs_ack = move || totals.with(|t| t.updates + t.conflicts > 0);
    let locked = move || snapshot.with(|s| s.as_ref().is_some_and(|s| s.environment.game_running));
    let disabled = move || {
        let t = totals.get();
        saving.get()
            || locked()
            || t.changes == 0
            || t.duplicate
            || (t.dll && !trusted.get())
            || (needs_ack() && !confirmed.get())
            || (target.get().is_empty() && pack_name.get().trim().is_empty())
    };
    let submit = move |_| {
        if disabled() {
            return;
        }
        let id = target.get_untracked();
        install.run(InstallLocalModsRequest {
            scan_id: plan.with_value(|p| p.scan_id.clone()),
            pack_id: (!id.is_empty()).then_some(id),
            name: pack_name.get_untracked(),
            indices: chosen.get_untracked().into_iter().map(|i| i as u32).collect(),
            trust_native: trusted.get_untracked(),
            confirm_changes: confirmed.get_untracked(),
        });
    };
    let source = plan.with_value(|p| p.version.as_ref().map(|v| format!("{} · v{v}", p.name)));
    let warnings = plan.with_value(|p| p.warnings.clone());
    view! {
        <fieldset class="local-form" disabled=move ||saving.get()>
            <div class="local-target">
                <label class="field"><span>"导入到"</span>
                    <select id="local-target" on:change=move |event|{
                        let id=target_value(&event);
                        chosen.set(plan.with_value(|p|all_choices(p,&id)));
                        target.set(id);reset_checks();
                    }>
                        <option value="" selected=move ||target.get().is_empty()>"＋ 新建整合包"</option>
                        <For each=move ||snapshot.with(|s|s.as_ref().map(|s|s.packs.clone()).unwrap_or_default())
                            key=|p|(p.id.clone(),p.name.clone(),p.version.clone()) let:pack>
                            {{
                                let id=pack.id.clone();
                                view!{<option value=pack.id selected=move ||target.get()==id>{format!("{} · v{}",pack.name,pack.version)}</option>}
                            }}
                        </For>
                    </select>
                </label>
                {move ||if target.get().is_empty() {
                    view!{<label class="field"><span>"整合包名称"</span>
                        <input id="local-name" maxlength="80" prop:value=move ||pack_name.get()
                            on:input=move |event|pack_name.set(event_target_value(&event))/>
                    </label>}.into_any()
                }else{
                    view!{<p class="local-preserve">{icon("shield",17)}<span>"更新同名模组，保留开关、顺序和存档绑定。"</span></p>}.into_any()
                }}
            </div>
            <div class="local-count">
                <b>{source.clone().unwrap_or_else(||format!("识别到 {count} 个模组"))}</b>
                <div class="actions">
                    <button class="text-button" id="local-all" on:click=move |_|{
                        chosen.set(plan.with_value(|p|all_choices(p,&target.get_untracked())));reset_checks();
                    }>"全选"</button>
                    <button class="text-button" id="local-none" on:click=move |_|{chosen.set(Picked::new());reset_checks();}>"清空"</button>
                </div>
            </div>
            <div class="local-items" role="group" aria-label="识别到的模组">
                {(0..count).map(move |i|{
                    let row=plan.with_value(|p|p.items[i].clone());
                    let change=Memo::new(move |_|changes.with(|c|c.get(i).cloned().unwrap_or_default()));
                    let off=move ||!available(Some(&change.get()));
                    let status=move ||{
                        let c=change.get();
                        if c.blocked.is_some() {"重名"} else if c.identical {"已安装"} else if c.replaces.is_some() {"更新"} else {"新增"}
                    };
                    let clash=move || {
                        let c=change.get();
                        if let Some(reason)=c.blocked{return Some(reason);}
                        if c.identical{return None;}
                        if let Some(reason)=c.conflicts.first(){return Some(reason.clone());}
                        plan.with_value(|p|chosen.with(|set|p.items[i].overlaps.iter()
                            .find(|o|set.contains(&(o.index as usize))).map(|o|format!("{} 与「{}」重叠",o.file,p.items[o.index as usize].name))))
                    };
                    let label=match row.entry.as_deref() {Some(name)=>format!("插件 · {name}"),None=>"游戏资源".into()};
                    let state=if row.enabled {""} else {" · 默认停用"};
                    let info=format!("{label} · {} 个文件 · {}{state}",row.files,format_bytes(row.bytes));
                    view!{
                        <label class="local-item" class:ineligible=off>
                            <input type="checkbox" class="local-choice" aria-label=row.name.clone() disabled=off
                                prop:checked=move || chosen.with(|c|c.contains(&i)) && !off()
                                on:change=move |ev|{
                                    let on=target_checked(&ev);
                                    chosen.update(|set|{if on{set.insert(i);}else{set.remove(&i);}});
                                    reset_checks();
                                }/>
                            <span class="local-mod">
                                <b title=row.origin>{row.name}</b>
                                <small>{info}</small>
                                {move ||clash().map(|reason|view!{<small class="local-clash">{icon("alert",14)}{reason}</small>})}
                            </span>
                            <span class="local-status" data-action=status>{status}</span>
                        </label>
                    }
                }).collect_view()}
            </div>
            {(!warnings.is_empty()).then(||view!{
                <div class="local-warnings">{warnings.into_iter().map(|w|view!{<p>{w}</p>}).collect_view()}</div>
            })}
            {move ||totals.with(|t|t.dll).then(||view!{
                <label class="local-ack"><input id="local-trust" type="checkbox" prop:checked=move ||trusted.get()
                    on:change=move |ev|trusted.set(target_checked(&ev))/>
                    <span>"我信任所选 DLL 的来源。启用后，游戏会加载这些插件。"</span>
                </label>
            })}
            {move || (needs_ack()&&!totals.with(|t|t.duplicate)).then(||view!{
                <label class="local-ack"><input id="local-confirm" type="checkbox" prop:checked=move ||confirmed.get()
                    on:change=move |ev|confirmed.set(target_checked(&ev))/>
                    <span>{move || match totals.get(){
                        t if t.conflicts>0 && t.updates>0=>"确认更新并保留冲突项。重叠资源不会自动合并。",
                        t if t.conflicts>0=>"仍然导入冲突项。重叠资源不会自动合并。",
                        _=>"确认更新这些模组。原开关和加载顺序会保留。",
                    }}</span>
                </label>
            })}
            {move ||totals.with(|t|t.duplicate).then(||view!{<p class="local-clash">"同名 DLL 只能选择一个版本。"</p>})}
            {move ||locked().then(||view!{<p class="local-clash">"退出游戏后才能确认导入。"</p>})}
            <footer>
                <span class="local-total" aria-live="polite">{move ||{
                    let t=totals.get();
                    if t.changes==0 {"没有选中可导入的模组".to_owned()}
                    else {format!("新增 {} · 更新 {} · {}",t.changes-t.updates,t.updates,format_bytes(t.bytes))}
                }}</span>
                <div class="actions">
                    <button class="btn outline" id="local-back" on:click=move |_|back.run(())>"重新选择"</button>
                    <button class="btn primary" id="local-submit" disabled=disabled on:click=submit>
                        {move || if saving.get() {"正在导入…"} else if totals.get().updates>0 {"确认更新"} else {"确认导入"}}
                    </button>
                </div>
            </footer>
        </fieldset>
    }
}
