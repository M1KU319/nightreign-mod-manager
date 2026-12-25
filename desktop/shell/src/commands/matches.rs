//! 本机战绩。界面只能传账号和结构化的结算数据，不能指定读写路径。

use nightferry_contract::{
    AccountRequest, DeleteMatchRequest, MatchHistory, MatchHistoryRequest, SaveMatchRequest,
};
use tauri::State;

use super::{AppState, CommandResult, lock};

#[tauri::command]
pub fn set_damage_meter(
    state: State<'_, AppState>,
    request: nightferry_contract::SetDamageMeterRequest,
) -> CommandResult<nightferry_contract::Snapshot> {
    lock(&state)?.set_damage_meter(&request)
}

#[tauri::command]
pub fn match_history(
    state: State<'_, AppState>,
    request: MatchHistoryRequest,
) -> CommandResult<MatchHistory> {
    lock(&state)?.match_history(&request)
}

#[tauri::command]
pub fn save_match(
    state: State<'_, AppState>,
    request: AccountRequest<SaveMatchRequest>,
) -> CommandResult<MatchHistory> {
    lock(&state)?.save_match(&request.steam_id, &request.action)
}

#[tauri::command]
pub fn delete_match(
    state: State<'_, AppState>,
    request: AccountRequest<DeleteMatchRequest>,
) -> CommandResult<MatchHistory> {
    lock(&state)?.delete_match(&request.steam_id, &request.action)
}
