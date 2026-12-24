//! 记录页：每次出发的整合包、存档和 Mod 列表。

use leptos::prelude::*;
use nightferry_contract::{LaunchOutcome, LaunchRecord, Snapshot};

use super::format_time;

fn outcome_text(outcome: &LaunchOutcome) -> String {
    match outcome {
        LaunchOutcome::Running => "正在运行".to_owned(),
        LaunchOutcome::Exited { code: Some(code) } => format!("已退出，退出码 {code}"),
        LaunchOutcome::Exited { code: None } => "已退出".to_owned(),
        LaunchOutcome::Failed => "启动失败".to_owned(),
    }
}

#[component]
pub(super) fn Logs(snapshot: RwSignal<Option<Snapshot>>) -> impl IntoView {
    let records = move || {
        snapshot
            .get()
            .map(|snapshot| snapshot.recent_launches)
            .unwrap_or_default()
    };
    view! {
        <div class="page-head">
            <div>
                <h1>"记录"</h1>
                <p>"每次出发记录整合包、存档名和 Mod 列表，便于排错。"</p>
            </div>
        </div>
        <section class="panel">
            <For
                each=records
                key=|record: &LaunchRecord| (record.started_unix_ms, record.pack_id.clone(), outcome_text(&record.outcome))
                let:record
            >
                <details>
                    <summary>
                        {format!(
                            "{} · {} · {}",
                            format_time(record.started_unix_ms),
                            record.pack_name,
                            record.save_file
                        )}
                    </summary>
                    <div class="record-detail">
                        <p>{format!("整合包 {} · {}", record.pack_id, outcome_text(&record.outcome))}</p>
                        <ul>
                            <For each=move || record.mod_names.clone() key=|name| name.clone() let:name>
                                <li>{name}</li>
                            </For>
                        </ul>
                    </div>
                </details>
            </For>
            {move || records().is_empty().then(|| view! { <p class="hint">"还没有出发记录。"</p> })}
        </section>
    }
}
