//! 与宿主通信。
//!
//! 命令走 `window.__TAURI__.core.invoke`，事件走 `window.__TAURI__.event.listen`。
//! 数据一律经 JSON 文本传递（`JSON.stringify` → `serde_json`）：契约里的 64 位整数
//! 在 JSON 里是数字，JavaScript 的 Number 能精确表示到 2^53，文件大小和时间戳都在范围内。

use js_sys::{Array, Function, JSON, Object, Reflect};
use nightferry_contract::AppError;
use serde::de::DeserializeOwned;
use wasm_bindgen::{prelude::*, JsCast};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    async fn tauri_invoke(command: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], js_name = listen, catch)]
    async fn tauri_listen(event: &str, handler: &Function) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "dialog"], js_name = open, catch)]
    async fn tauri_dialog_open(options: JsValue) -> Result<JsValue, JsValue>;
}

/// 拼一个普通的 JS 对象，键名用 camelCase。
pub fn object(entries: &[(&str, JsValue)]) -> JsValue {
    let object = Object::new();
    for (key, value) in entries {
        Reflect::set(&object, &JsValue::from_str(key), value).expect("设置命令入参");
    }
    object.into()
}

/// 拼一个字符串数组（命令入参里的列表字段）。
pub fn string_array(values: &[String]) -> JsValue {
    let array = Array::new();
    for value in values {
        array.push(&JsValue::from_str(value));
    }
    array.into()
}

/// 调用宿主命令，返回契约里定义的类型。
pub async fn invoke<R: DeserializeOwned>(command: &str, args: JsValue) -> Result<R, String> {
    let value = tauri_invoke(command, args).await.map_err(error_text)?;
    from_js(&value)
}

/// 打开系统文件选择框（可多选），返回选中的本地路径；用户取消时返回空列表。
///
/// 走 Tauri 的 dialog 插件：`window.__TAURI__.dialog.open({ multiple: true })`，
/// 它返回 `string[] | string | null`。
pub async fn pick_files() -> Result<Vec<String>, String> {
    pick_paths(false).await
}

pub async fn pick_paths(folder: bool) -> Result<Vec<String>, String> {
    let options = object(&[
        ("multiple", JsValue::from_bool(true)),
        ("directory", JsValue::from_bool(folder)),
        ("title", JsValue::from_str(if folder { "选择模组或整合包文件夹" } else { "选择模组文件，可多选" })),
    ]);
    let value = tauri_dialog_open(options)
        .await
        .map_err(|_| "无法打开文件选择框".to_owned())?;
    if value.is_null() || value.is_undefined() {
        return Ok(Vec::new());
    }
    if let Some(text) = value.as_string() {
        return Ok(vec![text]);
    }
    let array: Array = value
        .dyn_into()
        .map_err(|_| "文件选择框返回的不是路径列表".to_owned())?;
    Ok(array.iter().filter_map(|item| item.as_string()).collect())
}

/// 订阅宿主事件；每次收到事件，把负载的 JSON 文本交给 `handler`。
pub async fn listen(event: &str, handler: impl Fn(String) + 'static) -> Result<(), String> {
    let callback = Closure::wrap(Box::new(move |event: JsValue| {
        let payload = Reflect::get(&event, &JsValue::from_str("payload")).unwrap_or(JsValue::UNDEFINED);
        if let Ok(text) = JSON::stringify(&payload) {
            handler(text.as_string().unwrap_or_default());
        }
    }) as Box<dyn FnMut(JsValue)>);
    tauri_listen(event, callback.as_ref().unchecked_ref())
        .await
        .map_err(error_text)?;
    // 监听器要活到程序结束，不能在这里释放。
    callback.forget();
    Ok(())
}

fn from_js<R: DeserializeOwned>(value: &JsValue) -> Result<R, String> {
    let text = JSON::stringify(value).map_err(|_| "宿主返回的数据不是 JSON".to_owned())?;
    let text = text.as_string().ok_or_else(|| "宿主返回的数据不是文本".to_owned())?;
    serde_json::from_str(&text).map_err(|error| format!("宿主返回的数据不符合契约：{error}"))
}

/// 宿主拒绝命令时给的是契约里的 `AppError`。
fn error_text(value: JsValue) -> String {
    match from_js::<AppError>(&value) {
        Ok(error) => error.message,
        Err(_) => "宿主没有返回可读的错误".to_owned(),
    }
}

/// WebView 可能阻止访问剪贴板。等待 writeText 的 Promise 后再提示复制成功。
pub async fn copy_text(text: &str) -> Result<(), JsValue> {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into())?;
    let clipboard = Reflect::get(&navigator, &"clipboard".into())?;
    let write: Function = Reflect::get(&clipboard, &"writeText".into())?.dyn_into()?;
    let promise = write.call1(&clipboard, &JsValue::from_str(text))?;
    wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&promise)).await?;
    Ok(())
}
