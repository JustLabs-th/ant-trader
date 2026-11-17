#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use ant_core::CancellationToken;
use ant_trader::{
    agent::{
        self,
        chat::{ChatEvent, RunChat},
        AgentJournal, AgentRequest, Progress,
    },
    runs,
};
use serde_json::{json, Value};
use tauri::{ipc::Channel, AppHandle, Manager, State};

/// Cancels the agent run in progress, if any.
#[derive(Default)]
struct AgentRun(Mutex<Option<CancellationToken>>);

/// Conversations about saved runs, kept for follow-up questions, and the
/// answer in progress.
#[derive(Default)]
struct Chats {
    open: Mutex<HashMap<String, Arc<tokio::sync::Mutex<RunChat>>>>,
    answering: Mutex<Option<CancellationToken>>,
}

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

#[tauri::command]
fn cancel_agent(running: State<'_, AgentRun>) {
    if let Some(token) = running.0.lock().ok().and_then(|slot| slot.clone()) {
        token.cancel();
    }
}

/// Asks the agent about a saved run; the answer streams to `on_event`.
/// Follow-up questions about the same run keep the conversation.
#[tauri::command]
async fn ask_run(
    id: String,
    question: String,
    model: Option<String>,
    on_event: Channel<Value>,
    app: AppHandle,
    chats: State<'_, Chats>,
) -> Result<String, String> {
    if question.trim().is_empty() {
        return Err("type a question".into());
    }
    let existing = chats
        .open
        .lock()
        .map_err(|_| "chat state is unavailable")?
        .get(&id)
        .cloned();
    let chat = match existing {
        Some(chat) => chat,
        None => {
            let dir = runs_dir(&app)?;
            let run = id.clone();
            let (client, model, journal) = blocking(move || {
                let journal = runs::load(&dir, &run)?;
                let (client, model) = agent::llm::client_from_ant_settings(model)?;
                Ok((client, model, journal))
            })
            .await?;
            let chat = Arc::new(tokio::sync::Mutex::new(RunChat::new(client, model, journal)));
            chats
                .open
                .lock()
                .map_err(|_| "chat state is unavailable")?
                .insert(id, Arc::clone(&chat));
            chat
        }
    };
    let cancel = CancellationToken::new();
    *chats.answering.lock().map_err(|_| "chat state is unavailable")? = Some(cancel.clone());
    let mut on_chat_event = move |event: ChatEvent| {
        let _ = on_event.send(json!(event));
    };
    let answer = chat.lock().await.ask(&question, &mut on_chat_event, &cancel).await;
    if let Ok(mut slot) = chats.answering.lock() {
        *slot = None;
    }
    answer.map_err(message)
}

#[tauri::command]
fn stop_ask(chats: State<'_, Chats>) {
    if let Some(token) = chats.answering.lock().ok().and_then(|slot| slot.clone()) {
        token.cancel();
    }
}

fn main() {
    tauri::Builder::default()
        .manage(AgentRun::default())
        .manage(Chats::default())
        .invoke_handler(tauri::generate_handler![
            list_runs,
            load_run,
            run_agent,
            cancel_agent,
            ask_run,
            stop_ask
        ])
        .run(tauri::generate_context!())
        .expect("could not launch Ant Trader");
}
