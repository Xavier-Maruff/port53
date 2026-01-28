use port53;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::State;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageData {
    pub url: String,
    pub content: String,
}

type CommandResult<T> = Result<T, port53::P53Error>;

struct BrowserState {
    history: Vec<PageData>,
    current_index: Option<usize>,
    client: port53::P53Client,
}

impl BrowserState {
    fn new() -> Self {
        Self {
            history: Vec::new(),
            current_index: None,
            //just panic if it fails, who cares
            client: port53::P53Client::new().unwrap(),
        }
    }
}

#[tauri::command]
async fn navigate(url: String, state: State<'_, Mutex<BrowserState>>) -> CommandResult<PageData> {
    let (domain, route) = port53::P53Client::parse_url(&url)?;

    let client = {
        let state = state
            .lock()
            .map_err(|_| port53::P53Error::SystemError("Failed to lock state".to_string()))?;
        state.client.clone()
    };

    let content = client.request(&domain, &route).await?;

    let page = PageData {
        url: url.clone(),
        content,
    };

    let mut state = state
        .lock()
        .map_err(|_| port53::P53Error::SystemError("Failed to lock state".to_string()))?;

    if let Some(index) = state.current_index {
        if index < state.history.len() - 1 {
            state.history.truncate(index + 1);
        }
    }

    if state.history.len() == 0 || state.history[state.current_index.unwrap_or(0)].url != url {
        state.history.push(page.clone());
        state.current_index = Some(state.history.len() - 1);
    }

    Ok(page)
}

#[tauri::command]
async fn go_back(state: State<'_, Mutex<BrowserState>>) -> CommandResult<Option<PageData>> {
    let mut state = state
        .lock()
        .map_err(|_| port53::P53Error::SystemError("Failed to lock state".to_string()))?;

    if let Some(index) = state.current_index {
        if index > 0 {
            state.current_index = Some(index - 1);
            return Ok(Some(state.history[index - 1].clone()));
        }
    }

    Ok(None)
}

#[tauri::command]
async fn go_forward(state: State<'_, Mutex<BrowserState>>) -> CommandResult<Option<PageData>> {
    let mut state = state
        .lock()
        .map_err(|_| port53::P53Error::SystemError("Failed to lock state".to_string()))?;

    if let Some(index) = state.current_index {
        if index < state.history.len() - 1 {
            state.current_index = Some(index + 1);
            return Ok(Some(state.history[index + 1].clone()));
        }
    }

    Ok(None)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Mutex::new(BrowserState::new()))
        .invoke_handler(tauri::generate_handler![navigate, go_back, go_forward,])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
