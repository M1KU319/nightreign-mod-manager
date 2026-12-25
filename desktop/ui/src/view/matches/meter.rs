//! 内置模组按账号选择。整合包已带 DamageMeter 时，以包内设置为准。
use leptos::{prelude::*, task::spawn_local};
use nightferry_contract::Snapshot;
use wasm_bindgen::JsValue;

use super::{account_id, invoke, object};

#[component]
pub(super) fn Meter(
    snapshot: RwSignal<Option<Snapshot>>,
    selected: RwSignal<Option<String>>,
    page: super::super::Page,
    message: RwSignal<Option<String>>,
) -> impl IntoView {
    let busy = RwSignal::new(false);
    let account = Memo::new(move |_| account_id(snapshot));
    let status = Memo::new(move |_| {
        snapshot.with(|s| {
            s.as_ref()
                .map(|s| s.environment.damage_meter.clone())
                .unwrap_or_default()
        })
    });
    let running = move || snapshot.with(|s| s.as_ref().is_some_and(|s| s.environment.game_running));
    let no_packs = move || snapshot.with(|s| s.as_ref().is_some_and(|s| s.packs.is_empty()));
    let needs_save = move || {
        let selected = selected.get();
        snapshot.with(|s| {
            s.as_ref().is_some_and(|s| {
                s.packs
                    .iter()
                    .any(|p| Some(&p.id) == selected.as_ref() && p.bound_save.is_none())
            })
        })
    };
    let provided = move || {
        selected.with(|id| {
            id.as_ref()
                .is_some_and(|id| status.with(|s| s.provided_packs.contains(id)))
        })
    };
    let disabled = move || {
        selected.with(|id| {
            id.as_ref()
                .is_some_and(|id| status.with(|s| s.disabled_packs.contains(id)))
        })
    };
    let active = move || provided() || (!disabled() && status.with(|s| s.enabled && s.available));
    let toggle = move |_| {
        let Some(id) = account.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        let enabled = !status.with_untracked(|s| s.enabled);
        busy.set(true);
        spawn_local(async move {
            let request = object(&[
                ("steamId", JsValue::from_str(&id)),
                ("enabled", JsValue::from_bool(enabled)),
            ]);
            let result =
                invoke::<Snapshot>("set_damage_meter", object(&[("request", request)])).await;
            busy.set(false);
            if account.get_untracked().as_ref() != Some(&id) {
                return;
            }
            match result {
                Ok(value) => {
                    if selected.with_untracked(Option::is_none) {
                        selected.set(value.active_pack_id.clone());
                    }
                    snapshot.set(Some(value));
                    message.set(None);
                }
                Err(error) => message.set(Some(error)),
            }
        });
    };
    view! {
        <section class="panel meter-settings" aria-labelledby="meter-title">
            <div>
                <div class="matches-tools">
                    <h2 id="meter-title">"自动统计"</h2>
                    <span class="tag" role="status" data-tone=move || if active() { "ok" } else { "quiet" }>
                        {move || if provided() { "整合包已开启" } else if disabled() { "整合包已关闭" }
                            else if active() { "已开启" } else { "未开启" }}
                    </span>
                </div>
                <p>{move || {
                    if account.get().is_none() { "先到「存档」确认 Steam 账号。" }
                    else if disabled() { "当前整合包已停用 DamageMeter。到「模组」中启用它，再从首页启动游戏。" }
                    else if active() && needs_save() { "当前整合包还没绑定存档。绑定副本后，从首页启动游戏，每局结束自动弹出统计窗口。" }
                    else if provided() { "当前整合包自带 DamageMeter。每局结束自动弹出统计窗口，无需再开内置模组。" }
                    else if !status.with(|s| s.available) { "此客户端缺少内置模组。请安装附带 DamageMeter 的 Windows 版，或选择自带该模组的整合包。" }
                    else if no_packs() { "开启后会新建「独立出征」。到「存档」绑定副本，再从首页启动游戏，每局结束自动弹出统计窗口。" }
                    else if running() { "请保持客户端运行。退出游戏后可以更改下次启动的统计设置。" }
                    else { "从首页启动离线游戏，保持客户端运行。每局结束后自动保存战绩，弹窗显示输出和承伤。" }
                }}</p>
                <p class="hint">"开关仅对本账号生效。DamageMeter 会在队内同步战斗数据、装备和路线。队友也需开启，未同步的数值显示「未记录」。"</p>
                {move || {
                    let (target, label) = if account.get().is_none() || (active() && needs_save()) {
                        ("saves", "前往存档 ›")
                    } else if disabled() {
                        ("packs", "管理模组 ›")
                    } else { return None };
                    Some(view! { <button class="text-button" on:click=move |_| page.set(target)>{label}</button> })
                }}
            </div>
            <button class="ts-button" id="meter-toggle" type="button" class:quiet=move || status.with(|s| s.enabled)
                aria-pressed=move || status.with(|s| s.enabled.to_string())
                disabled=move || busy.get() || account.get().is_none() || running() ||
                    (!status.with(|s| s.enabled) && (!status.with(|s| s.available) || provided() || disabled()))
                on:click=toggle>
                {move || if busy.get() { "正在保存…" } else if status.with(|s| s.enabled) { "关闭内置统计" } else { "开启内置统计" }}
            </button>
        </section>
    }
}
