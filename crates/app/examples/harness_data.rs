//! 给界面桩件用：把演示宿主的快照、各整合包详情和存档指纹打印成一段 JS。
//!
//! 用法（由 `desktop/make-harness.sh` 调用）：
//! `cargo run -q -p nightferry-app --example harness_data > data.js`
//! 桩件的 `stub.js` 用这份数据在内存里模拟宿主，界面照常走 `window.__TAURI__`。
fn main() {
    let mut host = nightferry_app::sample_host(std::env::temp_dir().join("nightferry-sample-json")).expect("演示宿主");
    let snapshot = serde_json::to_value(host.snapshot()).expect("快照");
    let mut details = serde_json::Map::new();
    for id in nightferry_app::SAMPLE_PACK_IDS {
        details.insert(
            id.to_owned(),
            serde_json::to_value(host.pack_detail(id).expect("详情")).expect("详情"),
        );
    }
    let fingerprints: serde_json::Map<String, serde_json::Value> = nightferry_app::SAMPLE_PACK_IDS
        .into_iter()
        .map(|id| {
            let fingerprint = nightferry_domain::PackId::new(id).expect("标识").fingerprint();
            (id.to_owned(), serde_json::Value::from(fingerprint))
        })
        .collect();
    let unbound = nightferry_domain::PackId::new("unbound").expect("保留标识").fingerprint();
    let data = serde_json::json!({
        "snapshot": snapshot,
        "details": details,
        "fingerprints": fingerprints,
        "unboundFingerprint": unbound,
    });
    println!("window.__nightferryData = {data};");
}
