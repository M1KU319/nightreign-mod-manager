//! 存档页：列表、改绑、备份与还原、新建存档副本。

use leptos::{html, prelude::*, task::spawn_local};
use nightferry_contract::{BackupEntry, PackSummary, SaveEntry, SaveRole, Snapshot};
use wasm_bindgen::JsValue;

use super::{format_bytes, format_time, optional, target_value};
use crate::ipc::{invoke, object, string_array};

fn save_note(save: &SaveEntry) -> &'static str {
    if save.role == SaveRole::Vanilla {
        "原版存档，只读"
    } else if save.pending {
        "待 me3 首次启动时从原版存档复制"
    } else {
        "文件名即身份"
    }
}

#[component]
pub(super) fn Saves(
    snapshot: RwSignal<Option<Snapshot>>,
    selected: RwSignal<Option<String>>,
    message: RwSignal<Option<String>>,
) -> impl IntoView {
    let dialog = NodeRef::<html::Dialog>::new();
    let base = RwSignal::new(String::new());
    let bind = RwSignal::new(None::<String>);
    let name = RwSignal::new(String::new());

    let locked = move || {
        snapshot
            .get()
            .map(|snapshot| snapshot.environment.game_running)
            .unwrap_or(false)
    };
    let saves = move || snapshot.get().map(|snapshot| snapshot.saves).unwrap_or_default();
    let packs = move || snapshot.get().map(|snapshot| snapshot.packs).unwrap_or_default();
    let backups = move || snapshot.get().map(|snapshot| snapshot.backups).unwrap_or_default();
    let disk_saves = move || saves().into_iter().filter(|save| !save.pending).collect::<Vec<_>>();

    let load_name = move |bind_to_pack_id: Option<String>| {
        spawn_local(async move {
            let request = object(&[("bindToPackId", optional(bind_to_pack_id))]);
            match invoke::<String>("next_save_name", object(&[("request", request)])).await {
                Ok(value) => name.set(value),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let open_dialog = move |base_file: String| {
        base.set(base_file);
        let bind_to_pack_id = selected.get_untracked();
        bind.set(bind_to_pack_id.clone());
        load_name(bind_to_pack_id);
        if let Some(dialog) = dialog.get() {
            let _ = dialog.show_modal();
        }
    };

    let create = move |()| {
        spawn_local(async move {
            let request = object(&[
                ("baseFile", JsValue::from_str(&base.get_untracked())),
                ("bindToPackId", optional(bind.get_untracked())),
            ]);
            match invoke::<Snapshot>("create_save", object(&[("request", request)])).await {
                Ok(value) => {
                    snapshot.set(Some(value));
                    if let Some(dialog) = dialog.get() {
                        dialog.close();
                    }
                }
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let bind_save = move |pack_id: Option<String>, save_file: Option<String>| {
        let Some(pack_id) = pack_id else {
            return;
        };
        spawn_local(async move {
            let request = object(&[
                ("packId", JsValue::from_str(&pack_id)),
                ("saveFile", optional(save_file)),
            ]);
            match invoke::<Snapshot>("bind_save", object(&[("request", request)])).await {
                Ok(value) => snapshot.set(Some(value)),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let backup = move |file_name: String| {
        spawn_local(async move {
            let request = object(&[("fileName", JsValue::from_str(&file_name))]);
            match invoke::<Snapshot>("backup_save", object(&[("request", request)])).await {
                Ok(value) => snapshot.set(Some(value)),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let restore = move |backup_id: String| {
        spawn_local(async move {
            let request = object(&[("backupId", JsValue::from_str(&backup_id))]);
            match invoke::<Snapshot>("restore_backup", object(&[("request", request)])).await {
                Ok(value) => snapshot.set(Some(value)),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    let set_tags = move |file_name: String, tags: Vec<String>| {
        spawn_local(async move {
            let request = object(&[
                ("fileName", JsValue::from_str(&file_name)),
                ("tags", string_array(&tags)),
            ]);
            match invoke::<Snapshot>("set_save_tags", object(&[("request", request)])).await {
                Ok(value) => snapshot.set(Some(value)),
                Err(error) => message.set(Some(error)),
            }
        });
    };

    view! {
        <div class="page-head">
            <div>
                <h1>"存档"</h1>
                <p>"存档目录是 %APPDATA%\\Nightreign\\<SteamID>\\，整个目录被 Steam 云同步。每个版本一个独立文件名，不做原地覆盖。"</p>
            </div>
            <div class="tools">
                <button
                    class="ts-button"
                    id="saves-new"
                    disabled=locked
                    on:click=move |_| {
                        let first = disk_saves().first().map(|save| save.file_name.clone()).unwrap_or_default();
                        open_dialog(first);
                    }
                >
                    "新建存档副本"
                </button>
            </div>
        </div>
        {move || {
            locked().then(|| {
                view! {
                    <p class="notice" data-tone="warn">
                        <b>"游戏正在运行"</b>
                        "存档写操作已停用，退出游戏后再试。"
                    </p>
                }
            })
        }}
        <div class="table-wrap">
            <table>
                <thead>
                    <tr>
                        <th scope="col">"文件名"</th>
                        <th scope="col">"大小"</th>
                        <th scope="col">"修改时间"</th>
                        <th scope="col">"绑定整合包"</th>
                        <th scope="col">"伴随 .bak"</th>
                        <th scope="col">"标签"</th>
                        <th scope="col">
                            <span class="sr-only">"操作"</span>
                        </th>
                    </tr>
                </thead>
                <tbody>
                    <For
                        each=saves
                        key=move |save: &SaveEntry| {
                            (
                                save.file_name.clone(),
                                save.bound_pack_id.clone(),
                                save.writable,
                                save.pending,
                                save.size_bytes,
                                save.modified_unix_ms,
                                save.tags.clone(),
                                locked(),
                            )
                        }
                        let:save
                    >
                        {{
                            let file_name = save.file_name.clone();
                            let bound_pack_id = save.bound_pack_id.clone();
                            let options_bound = bound_pack_id.clone();
                            let vanilla = save.role == SaveRole::Vanilla;
                            let pending = save.pending;
                            let copy_base = file_name.clone();
                            let backup_name = file_name.clone();
                            let bind_file = file_name.clone();
                            let unbind_from = bound_pack_id.clone();
                            let tag_file = file_name.clone();
                            let add_file = file_name.clone();
                            let tag_label = file_name.clone();
                            let tags = save.tags.clone();
                            let remaining: Vec<(String, Vec<String>)> = tags
                                .iter()
                                .map(|tag| {
                                    let others = tags.iter().filter(|other| *other != tag).cloned().collect();
                                    (tag.clone(), others)
                                })
                                .collect();
                            let tag_input = NodeRef::<html::Input>::new();
                            view! {
                                <tr>
                                    <th scope="row" data-label="文件名">
                                        <div class="cell-stack">
                                            <span class="mono">{file_name.clone()}</span>
                                            <small>{save_note(&save)}</small>
                                        </div>
                                    </th>
                                    <td class="num" data-label="大小">{format_bytes(save.size_bytes)}</td>
                                    <td class="num" data-label="修改时间">
                                        {if pending { "—".to_owned() } else { format_time(save.modified_unix_ms) }}
                                    </td>
                                    <td data-label="绑定整合包">
                                        {if vanilla {
                                            view! { <span class="tag" data-tone="vanilla">"原版 · 不绑定"</span> }.into_any()
                                        } else {
                                            view! {
                                                <select
                                                    prop:value=bound_pack_id.clone().unwrap_or_default()
                                                    disabled=locked
                                                    aria-label=format!("把 {} 绑定给哪个整合包", file_name)
                                                    on:change=move |event| {
                                                        let value = target_value(&event);
                                                        if value.is_empty() {
                                                            bind_save(unbind_from.clone(), None);
                                                        } else {
                                                            bind_save(Some(value), Some(bind_file.clone()));
                                                        }
                                                    }
                                                >
                                                    <option value="" selected=bound_pack_id.is_none()>
                                                        "不绑定"
                                                    </option>
                                                    <For
                                                        each=packs
                                                        key=|pack: &PackSummary| pack.id.clone()
                                                        let:pack
                                                    >
                                                        <option
                                                            value=pack.id.clone()
                                                            selected=options_bound.as_deref() == Some(pack.id.as_str())
                                                        >
                                                            {pack.name.clone()}
                                                        </option>
                                                    </For>
                                                </select>
                                            }
                                                .into_any()
                                        }}
                                    </td>
                                    <td data-label="伴随 .bak">{if save.has_backup_companion { "有" } else { "无" }}</td>
                                    <td data-label="标签">
                                        <div class="tag-list">
                                            <For
                                                each=move || remaining.clone()
                                                key=|(tag, _)| tag.clone()
                                                let:entry
                                            >
                                                {{
                                                    let remove_file = tag_file.clone();
                                                    view! {
                                                        <span class="tag">
                                                            {entry.0.clone()}
                                                            <button
                                                                type="button"
                                                                aria-label=format!("删除标签 {}", entry.0)
                                                                on:click=move |_| set_tags(remove_file.clone(), entry.1.clone())
                                                            >
                                                                "×"
                                                            </button>
                                                        </span>
                                                    }
                                                }}
                                            </For>
                                        </div>
                                        <form
                                            class="tag-add"
                                            on:submit=move |event| {
                                                event.prevent_default();
                                                let Some(input) = tag_input.get() else {
                                                    return;
                                                };
                                                let value = input.value();
                                                if value.trim().is_empty() {
                                                    return;
                                                }
                                                let mut next = tags.clone();
                                                next.push(value);
                                                set_tags(add_file.clone(), next);
                                                input.set_value("");
                                            }
                                        >
                                            <input
                                                type="text"
                                                class="tag-input"
                                                node_ref=tag_input
                                                maxlength="20"
                                                placeholder="加标签"
                                                aria-label=format!("给 {} 加标签", tag_label)
                                            />
                                            <button type="submit" class="ts-button quiet small">
                                                "添加"
                                            </button>
                                        </form>
                                    </td>
                                    <td data-label="">
                                        <div class="row-actions">
                                            <button
                                                class="ts-button quiet small"
                                                disabled=move || locked() || pending
                                                on:click=move |_| open_dialog(copy_base.clone())
                                            >
                                                "复制为新副本"
                                            </button>
                                            <button
                                                class="ts-button quiet small"
                                                disabled=move || locked() || pending
                                                on:click=move |_| backup(backup_name.clone())
                                            >
                                                "备份"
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
        <p class="hint">"按文件名识别存档：NR 开头、.sl2 结尾。备份放在程序自己的数据目录，不进 Steam 云。"</p>
        <section class="panel">
            <h2>"备份"</h2>
            <ul class="plan">
                <For
                    each=backups
                    key=move |backup: &BackupEntry| (backup.id.clone(), locked())
                    let:backup
                >
                    {{
                        let id = backup.id.clone();
                        // 原版存档只读：它的备份不能还原覆盖。
                        let vanilla = backup.save_file == "NR0000.sl2";
                        view! {
                            <li>
                                <span class="mod-name">{backup.save_file.clone()}</span>
                                <span class="tag">{format_time(backup.created_unix_ms)}</span>
                                <span class="detail">
                                    {format_bytes(backup.size_bytes)}
                                    {if vanilla { " · 原版存档只读，不能还原覆盖" } else { "" }}
                                </span>
                                <div class="row-actions">
                                    <button
                                        class="ts-button quiet small"
                                        disabled=move || locked() || vanilla
                                        on:click=move |_| restore(id.clone())
                                    >
                                        "还原"
                                    </button>
                                </div>
                            </li>
                        }
                    }}
                </For>
            </ul>
            {move || backups().is_empty().then(|| view! { <p class="hint">"还没有备份。"</p> })}
        </section>
        <dialog node_ref=dialog aria-labelledby="new-save-title">
            <form
                method="dialog"
                on:submit=move |event| {
                    event.prevent_default();
                    create(());
                }
            >
                <h2 id="new-save-title">"新建存档副本"</h2>
                <p class="dialog-note">
                    "底本是原版存档时，文件由 me3 首次启动时从它复制；底本是别的存档时，现在就复制一份，连同 .bak。"
                </p>
                <label class="field">
                    <span>"底本"</span>
                    <select
                        prop:value=move || base.get()
                        on:change=move |event| base.set(target_value(&event))
                    >
                        <For each=disk_saves key=|save: &SaveEntry| save.file_name.clone() let:save>
                            {{
                                let value = save.file_name.clone();
                                let selected_value = value.clone();
                                let vanilla = save.role == SaveRole::Vanilla;
                                let text = if vanilla { format!("{value}（原版）") } else { value.clone() };
                                view! {
                                    <option value=value selected=move || base.get() == selected_value>
                                        {text}
                                    </option>
                                }
                            }}
                        </For>
                    </select>
                </label>
                <label class="field">
                    <span>"新文件名"</span>
                    <input type="text" readonly prop:value=move || name.get() />
                </label>
                <label class="field">
                    <span>"绑定到整合包"</span>
                    <select
                        prop:value=move || bind.get().unwrap_or_default()
                        on:change=move |event| {
                            let value = target_value(&event);
                            let value = (!value.is_empty()).then_some(value);
                            bind.set(value.clone());
                            load_name(value);
                        }
                    >
                        <option value="" selected=move || bind.get().is_none()>
                            "不绑定"
                        </option>
                        <For each=packs key=|pack: &PackSummary| pack.id.clone() let:pack>
                            <option
                                value=pack.id.clone()
                                selected=move || bind.get().as_deref() == Some(pack.id.as_str())
                            >
                                {pack.name.clone()}
                            </option>
                        </For>
                    </select>
                </label>
                <div class="dialog-actions">
                    <button
                        type="button"
                        class="ts-button quiet"
                        on:click=move |_| {
                            if let Some(dialog) = dialog.get() {
                                dialog.close();
                            }
                        }
                    >
                        "取消"
                    </button>
                    <button type="submit" class="ts-button" id="new-save-create">
                        "创建"
                    </button>
                </div>
            </form>
        </dialog>
    }
}
