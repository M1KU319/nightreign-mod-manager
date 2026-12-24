use leptos::prelude::*;
use nightferry_contract::Snapshot;

use super::Page;

const ROUTES: [(&str, &str, &str); 5] = [
    ("launch", "首页", "home"),
    ("packs", "模组", "cube"),
    ("share", "分享与安装", "exchange"),
    ("saves", "存档", "save"),
    ("matches", "战绩", "trophy"),
];

pub(super) fn icon(name: &'static str, size: u16) -> impl IntoView {
    view! {
        <svg aria-hidden="true" width=size height=size viewBox="0 0 24 24" fill="none"
            stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round">
            {leptos::svg::r#use().attr("href", format!("icons.svg#{name}"))}
        </svg>
    }
}

#[component]
pub(super) fn Navigation(page: Page, snapshot: RwSignal<Option<Snapshot>>) -> impl IntoView {
    let navigate = move |id: &'static str| move |event: web_sys::MouseEvent| {
        event.prevent_default();
        page.set(id);
    };
    let route = move || match page.get() {
        "packs" => "mods",
        "matches" => "history",
        id => id,
    };
    view! {
        <a class="skip" href="#main">"跳到主要内容"</a>
        <header class="mast">
            <nav class="frame mast-inner" aria-label="主导航">
                <a class="brand" href="#launch" aria-label="NIGHTFERRY 首页" on:click=navigate("launch")>
                    <img class="brand-mark" width="52" height="52" src="preview/assets/nightferry.jpg" alt="" />
                    <strong>"NIGHTFERRY"</strong>
                </a>
                <div id="nav" data-page=route>
                    {ROUTES.into_iter().map(|(id, label, glyph)| view! {
                        <a href=format!("#{id}") aria-current=move || (page.get() == id).then_some("page")
                            on:click=navigate(id)>
                            {icon(glyph, 19)}<span>{label}</span>
                        </a>
                    }).collect_view()}
                </div>
                <div class="top-tools">
                    {move || snapshot.with(|s| s.as_ref().is_some_and(|s| s.sample))
                        .then(|| view! { <span class="demo-label" title="使用示例数据，不会启动真实游戏">"演示模式"</span> })}
                    {move || snapshot.with(|s| s.as_ref().is_some_and(|s| s.environment.nexus.api_key_present))
                        .then(|| view! {
                            <a class="icon-button" title="浏览 Nexus Mods" aria-label="浏览 Nexus Mods" href="#browse"
                                aria-current=move || (page.get() == "browse").then_some("page") on:click=navigate("browse")>
                                {icon("search", 20)}
                            </a>
                        })}
                    <a class="icon-button" title="启动记录与环境" aria-label="启动记录与环境" href="#logs"
                        aria-current=move || (page.get() == "logs").then_some("page") on:click=navigate("logs")>
                        {icon("rewind", 21)}
                    </a>
                </div>
            </nav>
        </header>
    }
}
