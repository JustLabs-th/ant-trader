#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

mod settings_ui;

use ant_core::CancellationToken;
use ant_trader::{
    agent::{
        self, AgentJournal, AgentRequest, Progress,
    },
    runs,
};
use serde_json::{json, Value};
use tauri::{ipc::Channel, AppHandle, Manager, State};

/// Cancels the agent run in progress, if any.
#[derive(Default)]
struct AgentRun(Mutex<Option<CancellationToken>>);

fn runs_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("runs"))
}

fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| e.to_string())?
        .map_err(message)
}

#[tauri::command]
async fn list_runs(app: AppHandle) -> Result<Value, String> {
    let dir = runs_dir(&app)?;
    blocking(move || Ok(serde_json::to_value(runs::list(&dir)?)?)).await
}

#[tauri::command]
async fn load_run(id: String, app: AppHandle) -> Result<Value, String> {
    let dir = runs_dir(&app)?;
    blocking(move || runs::load(&dir, &id)).await
}

/// Runs the agent on historical candles, streaming `Progress` messages to
/// `on_progress`, and saves the result to the run history. Returns its id.
/// Simulated fills only; no exchange credentials are used.
#[tauri::command]
async fn run_agent(
    request: AgentRequest,
    on_progress: Channel<Value>,
    app: AppHandle,
    running: State<'_, AgentRun>,
) -> Result<String, String> {
    request.validate().map_err(message)?;
    let cancel = CancellationToken::new();
    {
        let mut slot = running.0.lock().map_err(|_| "agent state is unavailable")?;
        if slot.is_some() {
            return Err("an agent run is already in progress".into());
        }
        *slot = Some(cancel.clone());
    }
    let result = drive_agent(request, &on_progress, &cancel).await;
    if let Ok(mut slot) = running.0.lock() {
        *slot = None;
    }
    let journal = Arc::new(result?);
    let dir = runs_dir(&app)?;
    let saved = Arc::clone(&journal);
    let id = blocking(move || runs::save(&dir, &saved)).await?;
    let _ = on_progress.send(json!(Progress::Finished {
        journal: &journal,
        run_id: Some(id.clone()),
    }));
    Ok(id)
}

async fn drive_agent(
    request: AgentRequest,
    on_progress: &Channel<Value>,
    cancel: &CancellationToken,
) -> Result<AgentJournal, String> {
    // Credentials and candles use blocking clients.
    let (mut decider, snapshot, request) = blocking(move || {
        let decider = request.decider()?;
        let snapshot = request.snapshot()?;
        Ok((decider, snapshot, request))
    })
    .await?;
    let decisions = agent::decision_count(&request.config, snapshot.candles.len());
    let _ = on_progress.send(json!(Progress::Started {
        snapshot: &snapshot,
        decisions,
        decider: decider.info(),
    }));
    let channel = on_progress.clone();
    let mut on_step = move |step: &agent::Step| {
        let _ = channel.send(json!(Progress::Step { step }));
    };
    let run = agent::run_with(&snapshot, request.config, decider.as_mut(), &mut on_step, cancel)
        .await
        .map_err(message)?;
    Ok(AgentJournal::new(snapshot, run))
}

/// Where saved runs are kept, for Settings › About.
#[tauri::command]
fn runs_folder(app: AppHandle) -> Result<String, String> {
    Ok(runs_dir(&app)?.display().to_string())
}

#[tauri::command]
fn cancel_agent(running: State<'_, AgentRun>) {
    if let Some(token) = running.0.lock().ok().and_then(|slot| slot.clone()) {
        token.cancel();
    }
}

fn main() {
    tauri::Builder::default()
        .manage(AgentRun::default())
        .invoke_handler(tauri::generate_handler![
            list_runs,
            load_run,
            run_agent,
            cancel_agent,
            runs_folder,
            settings_ui::settings_get,
            settings_ui::settings_put,
            settings_ui::settings_test,
            settings_ui::provider_save,
            settings_ui::provider_remove,
            settings_ui::provider_key_remove,
            settings_ui::models_list,
        ])
        .run(tauri::generate_context!())
        .expect("could not launch Ant Trader");
}
