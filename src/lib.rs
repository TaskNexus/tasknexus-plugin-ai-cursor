use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const PLUGIN_ID: &str = "ai_cursor";
pub const PROVIDER_KEY: &str = "cursor";
pub const DISPLAY_NAME: &str = "Cursor";
pub const DEFAULT_EXECUTABLE: &str = "cursor-agent";
pub const SERVICE_NAME: &str = "ai.provider.cursor";
pub const MODULE_ID: &str = "ai.cursor";
pub const MODULE_SERVICE_NAME: &str = "agent.module_provider.ai_cursor";

const DOWNLOAD_URL_TEMPLATE: &str =
    "https://downloads.cursor.com/lab/{version}/{os}/{arch}/agent-cli-package.tar.gz";
const STDERR_TAIL_CHARS: usize = 2000;
const BASE_ARGS: [&str; 5] = [
    "-p",
    "--output-format",
    "stream-json",
    "--stream-partial-output",
    "--trust",
];
const FORCE_FLAG: &str = "--force";
const NOISY_ARG_KEYS: [&str; 13] = [
    "toolCallId",
    "conversationId",
    "requestId",
    "parsingResult",
    "simpleCommands",
    "hasInputRedirect",
    "hasOutputRedirect",
    "adminCommandDenylist",
    "fileOutputThresholdBytes",
    "closeStdin",
    "timeoutBehavior",
    "hardTimeout",
    "skipApproval",
];
const RESULT_TEXT_KEYS: [&str; 7] = [
    "interleavedOutput",
    "content",
    "output",
    "text",
    "error",
    "reason",
    "message",
];
const RESULT_META_KEYS: [&str; 4] = [
    "isBackground",
    "sandboxPolicy",
    "terminalsFolder",
    "pid",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ParseState {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub error_emitted: bool,
    #[serde(default)]
    pub usage_emitted: bool,
    #[serde(default)]
    pub segment_text: String,
    #[serde(default)]
    pub segment_deltas: usize,
    #[serde(default)]
    pub answer_text: String,
    #[serde(default)]
    pub text_emitted: bool,
    #[serde(default)]
    pub pending_separator: bool,
    #[serde(default)]
    pub thought_emitted: bool,
    #[serde(default)]
    pub pending_thought_separator: bool,
    #[serde(default)]
    pub started_tool_ids: Vec<String>,
    #[serde(default)]
    pub model_call_usage: BTreeMap<String, i64>,
}

pub fn provider_metadata() -> Value {
    json!({
        "provider": PROVIDER_KEY,
        "display_name": DISPLAY_NAME,
        "icon": "icon-[ri--cursor-ai-line]",
        "default_executable": DEFAULT_EXECUTABLE,
        "default_runner": "direct",
        "supports_native_session": true,
        "supports_model_override": true,
        "supports_dynamic_mcp": false,
        "supported_presets": {
            "execution_mode": ["read_only", "workspace_edit", "auto"]
        },
        "suggested_models": [
            "auto",
            "composer-2.5",
            "claude-sonnet-5-thinking-high",
            "claude-opus-5-5-high",
            "gpt-5.3-codex"
        ],
        "credential_fields": [
            {
                "key": "CURSOR_API_KEY",
                "label": "API Key",
                "type": "secret",
                "placeholder": "key_...",
                "description": "留空则使用 Runner HOME 中的 CLI 登录态。"
            }
        ],
        "secret_env_keys": ["CURSOR_API_KEY"],
        "auth": {
            "modes": ["browser_oauth", "api_key"],
            "default_mode": "browser_oauth",
            "browser_login": {
                "supported": true,
                "flow": "browser_poll",
                "label": "Cursor 账号浏览器登录",
                "description": "在 Runner 容器中运行 cursor-agent login（NO_OPEN_BROWSER=1），打开授权链接确认登录后会自动完成凭证写入。",
                "input_placeholder": "",
                "supports_status": true,
                "supports_logout": true,
                "options": []
            }
        },
        "option_fields": [
            {
                "key": "force",
                "label": "自动允许所有命令",
                "type": "bool",
                "scope": "runtime",
                "default": false,
                "dangerous": true,
                "description": "对应 --force（别名 --yolo，Run Everything）：除明确拒绝的命令外，Agent 不经确认执行任意 shell 命令、修改任意文件。只应在隔离的 Runner 中使用。"
            }
        ]
    })
}

pub fn module_catalog(cli_version: &str) -> Value {
    json!([
        {
            "id": MODULE_ID,
            "name": DISPLAY_NAME,
            "kind": "tool",
            "source_type": "url",
            "url": DOWNLOAD_URL_TEMPLATE,
            "strip_components": 1,
            "default_version": cli_version.trim(),
            "requires": [],
            "bins": { DEFAULT_EXECUTABLE: DEFAULT_EXECUTABLE },
            "check": [DEFAULT_EXECUTABLE, "--version"]
        }
    ])
}

pub fn module_specs(agent: &Value, cli_version: &str) -> Result<Value, String> {
    let has_ai_feature = agent
        .get("features")
        .and_then(Value::as_array)
        .is_some_and(|features| features.iter().any(|item| item.as_str() == Some("ai")));
    if !has_ai_feature {
        return Ok(json!([]));
    }
    let trimmed = cli_version.trim();
    if trimmed.is_empty() {
        return Ok(json!([]));
    }
    validate_cli_version(trimmed)?;
    Ok(json!([
        {
            "id": MODULE_ID,
            "kind": "tool",
            "version": trimmed,
            "requires": [],
            "bins": { DEFAULT_EXECUTABLE: DEFAULT_EXECUTABLE },
            "entry": [],
            "check": [DEFAULT_EXECUTABLE, "--version"]
        }
    ]))
}

pub fn validate_session_id(session_id: &str) -> Result<(), String> {
    if session_id.is_empty() || session_id.len() > 128 {
        return Err(format!("非法的 Cursor 会话 ID：{session_id:?}"));
    }
    let mut characters = session_id.chars();
    let first = characters.next().unwrap();
    if !first.is_ascii_alphanumeric() {
        return Err(format!("非法的 Cursor 会话 ID：{session_id:?}"));
    }
    if !characters.all(|character| {
        character.is_ascii_alphanumeric() || character == '_' || character == '-'
    }) {
        return Err(format!("非法的 Cursor 会话 ID：{session_id:?}"));
    }
    Ok(())
}

pub fn validate_cli_version(version: &str) -> Result<(), String> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > 64 {
        return Err(format!("CLI 版本号格式无效：{trimmed}"));
    }
    let first = trimmed.chars().next().unwrap();
    if !first.is_ascii_alphanumeric()
        || !trimmed.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '+' | '-')
        })
    {
        return Err(format!("CLI 版本号格式无效：{trimmed}"));
    }
    Ok(())
}

pub fn resolve_presets(presets: &Value) -> Value {
    let mut resolved = Map::new();
    let execution_mode = presets
        .get("execution_mode")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match execution_mode {
        "read_only" | "workspace_edit" => {
            resolved.insert("force".to_string(), Value::Bool(false));
        }
        "auto" => {
            resolved.insert("force".to_string(), Value::Bool(true));
        }
        _ => {}
    }
    Value::Object(resolved)
}

pub fn build_version_command(executable: Option<&str>) -> Vec<String> {
    let program = resolve_executable(executable);
    vec![program, "--version".to_string()]
}

pub fn build_list_models_command(executable: Option<&str>) -> Vec<String> {
    let program = resolve_executable(executable);
    vec![program, "--list-models".to_string()]
}

pub fn parse_models_output(stdout: &str) -> Vec<String> {
    let cleaned = strip_ansi(stdout);
    let mut models = Vec::new();
    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lowered = line.to_ascii_lowercase();
        if lowered.starts_with("available")
            || lowered.starts_with("tip:")
            || lowered.starts_with("loading")
            || lowered.starts_with("error:")
        {
            continue;
        }
        if let Some(model_name) = parse_cursor_model_line(line) {
            if !models.iter().any(|existing| existing == &model_name) {
                models.push(model_name);
            }
        }
    }
    models
}

pub fn build_auth_login_command(executable: Option<&str>) -> Value {
    let program = resolve_executable(executable);
    json!({
        "argv": [program, "login"],
        "env": { "NO_OPEN_BROWSER": "1" },
        "use_pty": true,
        "flow": "browser_poll"
    })
}

pub fn build_auth_status_command(executable: Option<&str>) -> Vec<String> {
    let program = resolve_executable(executable);
    vec![
        program,
        "status".to_string(),
        "--format".to_string(),
        "json".to_string(),
    ]
}

pub fn build_auth_logout_command(executable: Option<&str>) -> Vec<String> {
    let program = resolve_executable(executable);
    vec![program, "logout".to_string()]
}

pub fn parse_auth_output(output: &str) -> Value {
    let cleaned = strip_ansi(output);
    let mut auth_url = String::new();
    for candidate in extract_https_urls(&cleaned) {
        if candidate.contains("cursor.com") {
            auth_url = candidate;
            break;
        }
        if auth_url.is_empty() {
            auth_url = candidate;
        }
    }
    json!({
        "auth_url": auth_url,
        "user_code": "",
        "needs_input": false,
        "input_prompt": "",
        "hint": "在浏览器中确认 Cursor 登录后，本页面会自动检测完成，无需手动回填授权码。"
    })
}

pub fn parse_auth_status(return_code: i32, stdout: &str, stderr: &str) -> Value {
    let cleaned = strip_ansi(stdout).trim().to_string();
    if let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(&cleaned) {
        if !payload.is_empty() {
            let status_text = payload
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("");
            let logged_in = payload
                .get("isAuthenticated")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || status_text.eq_ignore_ascii_case("authenticated");
            let user_info = payload.get("userInfo").and_then(Value::as_object);
            let account = user_info
                .and_then(|info| {
                    info.get("email")
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .or_else(|| info.get("name").and_then(Value::as_str))
                })
                .unwrap_or("")
                .trim()
                .to_string();
            return json!({
                "logged_in": logged_in,
                "auth_method": if logged_in { "browser_oauth" } else { "none" },
                "account": account,
                "detail": status_text,
                "error": ""
            });
        }
    }
    let combined = format!("{stdout}\n{stderr}");
    let detail = truncate_chars(strip_ansi(&combined).trim(), 300);
    let logged_in = return_code == 0 && detail.to_ascii_lowercase().contains("logged in");
    json!({
        "logged_in": logged_in,
        "auth_method": if return_code == 0 { "browser_oauth" } else { "none" },
        "account": "",
        "detail": detail,
        "error": ""
    })
}

pub fn build_command(request: &Value) -> Result<Value, String> {
    let object = request
        .as_object()
        .ok_or_else(|| "命令构建请求必须是对象。".to_string())?;
    let prompt = value_to_string_or_empty(object.get("prompt"));
    let program = resolve_executable(object.get("executable").and_then(Value::as_str));
    let model = value_to_string_or_empty(object.get("model")).trim().to_string();
    let session_id = object
        .get("native_session_id")
        .or_else(|| object.get("session_id"))
        .map(|value| value_to_string_or_empty(Some(value)))
        .unwrap_or_default()
        .trim()
        .to_string();
    let extra_args = parse_string_list(object.get("extra_args"), "extra_args")?;

    let mut merged_options = Map::new();
    if let Some(execution_mode) = object.get("execution_mode").and_then(Value::as_str) {
        if let Value::Object(preset_options) =
            resolve_presets(&json!({ "execution_mode": execution_mode }))
        {
            for (key, value) in preset_options {
                merged_options.insert(key, value);
            }
        }
    }
    if let Some(raw_options) = object.get("options") {
        if !raw_options.is_null() {
            let options_object = raw_options
                .as_object()
                .ok_or_else(|| "options 必须是对象。".to_string())?;
            for (key, value) in options_object {
                merged_options.insert(key.clone(), value.clone());
            }
        }
    }
    let force = parse_strict_bool(merged_options.get("force"), "force")?;

    if !model.is_empty()
        && (model.starts_with('-') || model.contains(['\r', '\n', '\0']))
    {
        return Err(format!("不支持的 Cursor 模型名：{model:?}"));
    }
    if !session_id.is_empty() {
        validate_session_id(&session_id)?;
    }
    if has_non_empty_mcp(object.get("mcp_servers"), object.get("mcp_config_path")) {
        return Err(format!("{DISPLAY_NAME} 暂不支持按次动态挂载 MCP 服务。"));
    }

    let mut args: Vec<String> = BASE_ARGS.into_iter().map(str::to_string).collect();
    if !model.is_empty() {
        args.push("--model".to_string());
        args.push(model);
    }
    if !session_id.is_empty() {
        args.push("--resume".to_string());
        args.push(session_id);
    }
    if force {
        args.push(FORCE_FLAG.to_string());
    }
    args.extend(extra_args);

    let mut argv = Vec::with_capacity(args.len() + 1);
    argv.push(program.clone());
    argv.extend(args.iter().cloned());

    let env = parse_extra_env(object.get("extra_env"))?;

    Ok(json!({
        "program": program,
        "args": args,
        "argv": argv,
        "stdin": prompt,
        "env": env,
        "temp_files": []
    }))
}

pub fn create_parse_state() -> ParseState {
    ParseState::default()
}

pub fn parse_stdout_line(line: &str, state: &mut ParseState) -> Vec<Value> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(trimmed) else {
        return Vec::new();
    };
    dispatch_stream_payload(&payload, state)
}

pub fn finalize(return_code: i32, stderr_text: &str, state: &mut ParseState) -> Vec<Value> {
    let mut events = Vec::new();
    if !state.usage_emitted {
        if let Some(usage_event) = build_usage_event(&state.model_call_usage, None) {
            state.usage_emitted = true;
            events.push(usage_event);
        }
    }
    if return_code != 0 && !state.error_emitted {
        let tail = tail_text(stderr_text, STDERR_TAIL_CHARS);
        let message = if tail.is_empty() {
            format!("{DISPLAY_NAME} 进程异常退出（退出码 {return_code}）。")
        } else {
            tail
        };
        state.error_emitted = true;
        events.push(json!({ "type": "error", "message": message }));
    }
    events
}

pub fn dispatch_json(method: &str, payload: &Value) -> Result<Value, String> {
    match method {
        "get_metadata" => Ok(provider_metadata()),
        "resolve_presets" => {
            let presets = payload.get("presets").unwrap_or(payload);
            Ok(resolve_presets(presets))
        }
        "build_version_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_version_command(executable) }))
        }
        "build_command" => build_command(payload),
        "create_parse_state" => {
            serde_json::to_value(create_parse_state())
                .map_err(|error| format!("序列化解析状态失败：{error}"))
        }
        "parse_stdout_line" => {
            let line = payload.get("line").and_then(Value::as_str).unwrap_or("");
            let mut state = deserialize_parse_state(payload.get("state"));
            let events = parse_stdout_line(line, &mut state);
            Ok(json!({ "events": events, "state": state }))
        }
        "finalize" => {
            let return_code = payload
                .get("return_code")
                .or_else(|| payload.get("exit_code"))
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            let stderr_text = payload
                .get("stderr_text")
                .or_else(|| payload.get("stderr"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut state = deserialize_parse_state(payload.get("state"));
            let events = finalize(return_code, stderr_text, &mut state);
            Ok(json!({ "events": events, "state": state }))
        }
        "build_auth_login_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(build_auth_login_command(executable))
        }
        "build_auth_status_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_auth_status_command(executable) }))
        }
        "build_auth_logout_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_auth_logout_command(executable) }))
        }
        "parse_auth_output" => {
            let output = payload.get("output").and_then(Value::as_str).unwrap_or("");
            Ok(parse_auth_output(output))
        }
        "parse_auth_status" => {
            let return_code = payload
                .get("return_code")
                .or_else(|| payload.get("exit_code"))
                .and_then(Value::as_i64)
                .unwrap_or(-1) as i32;
            let stdout = payload.get("stdout").and_then(Value::as_str).unwrap_or("");
            let stderr = payload.get("stderr").and_then(Value::as_str).unwrap_or("");
            Ok(parse_auth_status(return_code, stdout, stderr))
        }
        "build_models_command" | "build_list_models_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_list_models_command(executable) }))
        }
        "parse_models_output" => {
            let stdout = payload.get("stdout").and_then(Value::as_str).unwrap_or("");
            Ok(json!({ "models": parse_models_output(stdout) }))
        }
        "build_list_models_http_request" => Ok(Value::Null),
        "parse_models_http_response" => Ok(json!({ "models": [] })),
        "list_models" => {
            if let Some(stdout) = payload.get("stdout").and_then(Value::as_str) {
                return Ok(json!({ "models": parse_models_output(stdout) }));
            }
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({
                "models": provider_metadata()["suggested_models"],
                "argv": build_list_models_command(executable)
            }))
        }
        "get_module_catalog" => {
            let version = extract_cli_version(payload)?;
            Ok(module_catalog(&version))
        }
        "get_module_specs" => {
            let agent = payload.get("agent").unwrap_or(payload);
            let version = extract_cli_version(payload)?;
            module_specs(agent, &version)
        }
        "set_module_version" => {
            let module_id = payload
                .get("module_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if module_id != MODULE_ID {
                return Err(format!("不支持更新模块：{module_id}"));
            }
            let raw_version = payload.get("version");
            let version = parse_cli_version_field(raw_version)?;
            Ok(json!({
                "module_id": MODULE_ID,
                "version": version,
                "config": { "cli_version": version },
                "sync_feature": "ai"
            }))
        }
        "validate_global_config" => {
            let raw_version = payload
                .get("cli_version")
                .or_else(|| payload.pointer("/config/cli_version"));
            let version = parse_cli_version_field(raw_version)?;
            Ok(json!({
                "valid": true,
                "cli_version": version,
                "config": { "cli_version": version }
            }))
        }
        "config_after_save" => {
            let raw_version = payload
                .pointer("/config/cli_version")
                .or_else(|| payload.get("cli_version"));
            let version = parse_cli_version_field(raw_version)?;
            let trigger_sync_agent_ids = collect_online_ai_agent_ids(payload.get("agents"));
            Ok(json!({
                "ok": true,
                "cli_version": version,
                "sync_feature": "ai",
                "sync_online_only": true,
                "trigger_sync_agent_ids": trigger_sync_agent_ids
            }))
        }
        other => Err(format!("不支持的 AI Provider Wasm 方法：{other}")),
    }
}

fn dispatch_stream_payload(payload: &Map<String, Value>, state: &mut ParseState) -> Vec<Value> {
    let event_type = payload.get("type").and_then(Value::as_str).unwrap_or("");
    match event_type {
        "system" => {
            if payload.get("subtype").and_then(Value::as_str) == Some("init") {
                return emit_session_event(payload.get("session_id"), state);
            }
            Vec::new()
        }
        "assistant" => handle_assistant(payload, state),
        "thinking" => handle_thinking(payload, state),
        "tool_call" => handle_tool_call(payload, state),
        "usage" => {
            accumulate_model_call_usage(payload, state);
            Vec::new()
        }
        "result" => handle_result(payload, state),
        _ => Vec::new(),
    }
}

fn emit_session_event(raw_session_id: Option<&Value>, state: &mut ParseState) -> Vec<Value> {
    let value = value_to_string_or_empty(raw_session_id).trim().to_string();
    if value.is_empty() || !state.session_id.is_empty() {
        return Vec::new();
    }
    state.session_id = value.clone();
    vec![json!({ "type": "session", "native_session_id": value })]
}

fn emit_text_event(text: &str, state: &mut ParseState) -> Value {
    state.segment_text.push_str(text);
    state.segment_deltas += 1;
    state.answer_text.push_str(text);
    let output_text = if state.pending_separator {
        state.pending_separator = false;
        format!("\n\n{text}")
    } else {
        text.to_string()
    };
    state.text_emitted = true;
    json!({ "type": "delta", "text": output_text })
}

fn emit_thought_event(text: &str, state: &mut ParseState) -> Value {
    let output_text = if state.pending_thought_separator {
        state.pending_thought_separator = false;
        format!("\n\n{text}")
    } else {
        text.to_string()
    };
    state.thought_emitted = true;
    json!({ "type": "thought", "text": output_text })
}

fn reset_segment(state: &mut ParseState) {
    state.segment_text.clear();
    state.segment_deltas = 0;
}

fn extract_assistant_blocks(payload: &Map<String, Value>) -> (String, String) {
    let Some(message) = payload.get("message").and_then(Value::as_object) else {
        return (String::new(), String::new());
    };
    let Some(content) = message.get("content") else {
        return (String::new(), String::new());
    };
    if let Some(text) = content.as_str() {
        return (text.to_string(), String::new());
    }
    let Some(blocks) = content.as_array() else {
        return (String::new(), String::new());
    };
    let mut text_parts = String::new();
    let mut thought_parts = String::new();
    for block in blocks {
        let Some(block_object) = block.as_object() else {
            continue;
        };
        let block_type = block_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("");
        if block_type == "text" {
            if let Some(text) = block_object.get("text").and_then(Value::as_str) {
                text_parts.push_str(text);
            }
        } else if block_type == "thinking" || block_type == "reasoning" {
            let thought = block_object
                .get("thinking")
                .or_else(|| block_object.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            thought_parts.push_str(thought);
        }
    }
    (text_parts, thought_parts)
}

fn handle_assistant(payload: &Map<String, Value>, state: &mut ParseState) -> Vec<Value> {
    let mut events = emit_session_event(payload.get("session_id"), state);
    let (text, thought) = extract_assistant_blocks(payload);
    let has_model_call_id = payload
        .get("model_call_id")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty());
    let mut is_flush = !payload.contains_key("timestamp_ms") || has_model_call_id;
    if !is_flush
        && !state.segment_text.is_empty()
        && state.segment_deltas >= 2
        && text == state.segment_text
    {
        is_flush = true;
    }
    if !is_flush {
        if !thought.is_empty() {
            events.push(emit_thought_event(&thought, state));
        }
        if !text.is_empty() {
            events.push(emit_text_event(&text, state));
        }
        return events;
    }
    let remainder = if state.segment_text.is_empty() {
        text.as_str()
    } else if let Some(suffix) = text.strip_prefix(&state.segment_text) {
        suffix
    } else {
        ""
    };
    if !thought.is_empty() && !state.thought_emitted {
        events.push(emit_thought_event(&thought, state));
    }
    if !remainder.is_empty() {
        events.push(emit_text_event(remainder, state));
    }
    reset_segment(state);
    events
}

fn handle_thinking(payload: &Map<String, Value>, state: &mut ParseState) -> Vec<Value> {
    let subtype = payload.get("subtype").and_then(Value::as_str).unwrap_or("");
    if subtype == "completed" {
        if state.thought_emitted {
            state.pending_thought_separator = true;
        }
        return Vec::new();
    }
    if subtype != "delta" {
        return Vec::new();
    }
    let text = payload.get("text").and_then(Value::as_str).unwrap_or("");
    if text.is_empty() {
        return Vec::new();
    }
    vec![emit_thought_event(text, state)]
}

fn handle_tool_call(payload: &Map<String, Value>, state: &mut ParseState) -> Vec<Value> {
    let subtype = payload.get("subtype").and_then(Value::as_str).unwrap_or("");
    let Some(tool_call) = payload.get("tool_call").and_then(Value::as_object) else {
        return Vec::new();
    };
    let call_id = payload
        .get("call_id")
        .or_else(|| tool_call.get("toolCallId"))
        .map(|value| value_to_string_or_empty(Some(value)))
        .unwrap_or_default();
    let mut kind = "";
    let mut body: Option<&Map<String, Value>> = None;
    for (key, value) in tool_call {
        if key.ends_with("ToolCall") {
            if let Some(body_object) = value.as_object() {
                kind = key.as_str();
                body = Some(body_object);
                break;
            }
        }
    }
    let empty_map = Map::new();
    let args = body
        .and_then(|object| object.get("args"))
        .and_then(Value::as_object)
        .unwrap_or(&empty_map);

    let mut events = Vec::new();
    let already_started = state.started_tool_ids.iter().any(|existing| existing == &call_id);
    if subtype == "started" || (subtype == "completed" && !already_started) {
        if !already_started {
            state.started_tool_ids.push(call_id.clone());
            reset_segment(state);
            state.answer_text.clear();
            if state.text_emitted {
                state.pending_separator = true;
            }
            events.push(json!({
                "type": "tool_call",
                "id": call_id,
                "name": resolve_tool_name(kind, args),
                "input": filter_tool_input(args)
            }));
        }
    }
    if subtype == "completed" {
        let (output, is_error) = parse_tool_result(body.and_then(|object| object.get("result")));
        events.push(json!({
            "type": "tool_result",
            "id": call_id,
            "output": output,
            "is_error": is_error
        }));
    }
    events
}

fn resolve_tool_name(kind: &str, arguments: &Map<String, Value>) -> String {
    if kind == "mcpToolCall" {
        let tool = arguments
            .get("toolName")
            .or_else(|| arguments.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let server = arguments
            .get("providerIdentifier")
            .or_else(|| arguments.get("serverIdentifier"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !tool.is_empty() && !server.is_empty() {
            return format!("mcp:{server}/{tool}");
        }
        return if tool.is_empty() {
            "mcp".to_string()
        } else {
            format!("mcp:{tool}")
        };
    }
    if let Some(prefix) = kind.strip_suffix("ToolCall") {
        if !prefix.is_empty() {
            return prefix.to_string();
        }
    }
    if kind.is_empty() {
        "tool".to_string()
    } else {
        kind.to_string()
    }
}

fn filter_tool_input(arguments: &Map<String, Value>) -> Value {
    let mut filtered = Map::new();
    for (key, value) in arguments {
        if !NOISY_ARG_KEYS.contains(&key.as_str()) {
            filtered.insert(key.clone(), value.clone());
        }
    }
    Value::Object(filtered)
}

fn extract_result_value_text(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_string();
    }
    let Some(object) = value.as_object() else {
        return serde_json::to_string(value).unwrap_or_default();
    };
    for key in RESULT_TEXT_KEYS {
        if let Some(field_value) = object.get(key) {
            if let Some(text) = field_value.as_str() {
                if !text.is_empty() {
                    return text.to_string();
                }
            }
            if key == "content" {
                if let Some(items) = field_value.as_array() {
                    let mut parts = Vec::new();
                    for item in items {
                        let inner = item.as_object().and_then(|map| map.get("text"));
                        if let Some(inner_text) = inner
                            .and_then(Value::as_object)
                            .and_then(|map| map.get("text"))
                            .and_then(Value::as_str)
                        {
                            parts.push(inner_text.to_string());
                        } else if let Some(inner_text) = inner.and_then(Value::as_str) {
                            parts.push(inner_text.to_string());
                        } else {
                            parts.push(serde_json::to_string(item).unwrap_or_default());
                        }
                    }
                    if !parts.is_empty() {
                        return parts.join("\n");
                    }
                }
            }
        }
    }
    let stdout = object.get("stdout").and_then(Value::as_str);
    let stderr = object.get("stderr").and_then(Value::as_str);
    if stdout.is_some() || stderr.is_some() || object.contains_key("interleavedOutput") {
        let mut parts = Vec::new();
        if let Some(text) = stdout {
            if !text.is_empty() {
                parts.push(text);
            }
        }
        if let Some(text) = stderr {
            if !text.is_empty() {
                parts.push(text);
            }
        }
        return parts.join("\n");
    }
    serde_json::to_string(value).unwrap_or_default()
}

fn parse_tool_result(raw_result: Option<&Value>) -> (String, bool) {
    let Some(result_object) = raw_result.and_then(Value::as_object) else {
        return (String::new(), false);
    };
    if result_object.is_empty() {
        return (String::new(), false);
    }
    let branch = result_object
        .iter()
        .find(|(key, _)| !RESULT_META_KEYS.contains(&key.as_str()));
    let Some((case_name, value)) = branch else {
        return (
            serde_json::to_string(result_object).unwrap_or_default(),
            false,
        );
    };
    if case_name == "success" {
        let is_error = value
            .as_object()
            .and_then(|object| object.get("isError"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        return (extract_result_value_text(value), is_error);
    }
    let mut output = extract_result_value_text(value);
    if case_name == "failure" {
        if let Some(exit_code) = value.as_object().and_then(|object| object.get("exitCode")) {
            let formatted_code = match exit_code {
                Value::Null => None,
                Value::Number(number) if number.as_i64() == Some(0) => None,
                Value::String(text) if text.is_empty() => None,
                Value::String(text) => Some(text.clone()),
                other => Some(other.to_string()),
            };
            if let Some(code_text) = formatted_code {
                if output.is_empty() {
                    output = format!("exit code {code_text}");
                } else {
                    output = format!("{output}\n(exit code {code_text})");
                }
            }
        }
    } else if output == "{}" || output.is_empty() {
        output = case_name.clone();
    }
    (output, true)
}

fn accumulate_model_call_usage(payload: &Map<String, Value>, state: &mut ParseState) {
    if payload.get("subtype").and_then(Value::as_str) != Some("model_call") {
        return;
    }
    let Some(usage) = payload.get("usage").and_then(Value::as_object) else {
        return;
    };
    for key in [
        "inputTokens",
        "outputTokens",
        "cacheReadTokens",
        "cacheWriteTokens",
    ] {
        if let Some(value) = parse_int_or_none(usage.get(key)) {
            let entry = state.model_call_usage.entry(key.to_string()).or_insert(0);
            *entry += value;
        }
    }
}

fn handle_result(payload: &Map<String, Value>, state: &mut ParseState) -> Vec<Value> {
    let mut events = emit_session_event(payload.get("session_id"), state);
    let subtype = payload.get("subtype").and_then(Value::as_str).unwrap_or("");
    let is_error = payload
        .get("is_error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || subtype.starts_with("error");
    let result_text = payload.get("result").and_then(Value::as_str);
    if is_error {
        let trimmed = result_text.map(str::trim).unwrap_or("");
        let message = if trimmed.is_empty() {
            let label = if subtype.is_empty() { "error" } else { subtype };
            format!("{DISPLAY_NAME} 运行失败（{label}）。")
        } else {
            trimmed.to_string()
        };
        state.error_emitted = true;
        events.push(json!({ "type": "error", "message": message }));
    } else {
        let answer = if !state.answer_text.is_empty() {
            state.answer_text.clone()
        } else {
            result_text.unwrap_or("").to_string()
        };
        if !answer.is_empty() {
            events.push(json!({ "type": "message", "text": answer }));
        }
    }

    let usage_source: BTreeMap<String, i64> =
        if let Some(usage_object) = payload.get("usage").and_then(Value::as_object) {
            extract_usage_map(usage_object)
        } else {
            state.model_call_usage.clone()
        };
    if let Some(usage_event) = build_usage_event(&usage_source, payload.get("duration_ms")) {
        state.usage_emitted = true;
        events.push(usage_event);
    }
    events
}

fn extract_usage_map(usage: &Map<String, Value>) -> BTreeMap<String, i64> {
    let mut collected = BTreeMap::new();
    for key in [
        "inputTokens",
        "outputTokens",
        "cacheReadTokens",
        "cacheWriteTokens",
    ] {
        if let Some(value) = parse_int_or_none(usage.get(key)) {
            collected.insert(key.to_string(), value);
        }
    }
    collected
}

fn build_usage_event(usage: &BTreeMap<String, i64>, duration_ms: Option<&Value>) -> Option<Value> {
    let mut event = Map::new();
    let input_tokens = usage.get("inputTokens").copied();
    let cache_read = usage.get("cacheReadTokens").copied();
    let cache_write = usage.get("cacheWriteTokens").copied();
    let output_tokens = usage.get("outputTokens").copied();
    if input_tokens.is_some() || cache_read.is_some() || cache_write.is_some() {
        let total_input =
            input_tokens.unwrap_or(0) + cache_read.unwrap_or(0) + cache_write.unwrap_or(0);
        event.insert("input_tokens".to_string(), json!(total_input));
    }
    if let Some(output) = output_tokens {
        event.insert("output_tokens".to_string(), json!(output));
    }
    if let Some(read) = cache_read {
        event.insert("cache_read_tokens".to_string(), json!(read));
    }
    if let Some(duration) = parse_int_or_none(duration_ms) {
        event.insert("duration_ms".to_string(), json!(duration));
    }
    if event.is_empty() {
        return None;
    }
    event.insert("type".to_string(), json!("usage"));
    Some(Value::Object(event))
}

fn resolve_executable(executable: Option<&str>) -> String {
    executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_EXECUTABLE)
        .to_string()
}

fn value_to_string_or_empty(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn parse_string_list(value: Option<&Value>, field_name: &str) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) if text.is_empty() => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items
            .iter()
            .map(|item| match item {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect()),
        _ => Err(format!("{field_name} 必须是字符串列表。")),
    }
}

fn parse_strict_bool(value: Option<&Value>, field_name: &str) -> Result<bool, String> {
    match value {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(format!("{field_name} 必须是布尔值。")),
        },
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(true),
            "" | "0" | "false" | "no" | "off" => Ok(false),
            _ => Err(format!("{field_name} 必须是布尔值。")),
        },
        _ => Err(format!("{field_name} 必须是布尔值。")),
    }
}

fn parse_int_or_none(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float_value| float_value as i64)),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if !trimmed.is_empty() && trimmed.chars().all(|character| character.is_ascii_digit()) {
                trimmed.parse::<i64>().ok()
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_extra_env(value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    let mut env = BTreeMap::new();
    let Some(raw) = value else {
        return Ok(env);
    };
    if raw.is_null() {
        return Ok(env);
    }
    let object = raw
        .as_object()
        .ok_or_else(|| "extra_env 必须是对象。".to_string())?;
    for (key, entry_value) in object {
        env.insert(key.clone(), value_to_string_or_empty(Some(entry_value)));
    }
    Ok(env)
}

fn has_non_empty_mcp(mcp_servers: Option<&Value>, mcp_config_path: Option<&Value>) -> bool {
    if let Some(servers) = mcp_servers {
        match servers {
            Value::Null => {}
            Value::Array(items) if items.is_empty() => {}
            _ => return true,
        }
    }
    if let Some(path) = mcp_config_path.and_then(Value::as_str) {
        if !path.trim().is_empty() {
            return true;
        }
    }
    false
}

fn deserialize_parse_state(raw_state: Option<&Value>) -> ParseState {
    raw_state
        .filter(|value| value.is_object())
        .and_then(|value| serde_json::from_value::<ParseState>(value.clone()).ok())
        .unwrap_or_default()
}

fn extract_cli_version(payload: &Value) -> Result<String, String> {
    let raw = payload
        .get("cli_version")
        .or_else(|| payload.pointer("/config/cli_version"))
        .or_else(|| payload.pointer("/global_config/cli_version"));
    parse_cli_version_field(raw)
}

fn parse_cli_version_field(raw: Option<&Value>) -> Result<String, String> {
    let version = match raw {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.trim().to_string(),
        _ => return Err("cli_version 必须是字符串。".to_string()),
    };
    validate_cli_version(&version)?;
    Ok(version)
}

fn collect_online_ai_agent_ids(raw_agents: Option<&Value>) -> Vec<Value> {
    let Some(agents) = raw_agents.and_then(Value::as_array) else {
        return Vec::new();
    };
    agents
        .iter()
        .filter(|agent| {
            let is_online = agent.get("status").and_then(Value::as_str) == Some("ONLINE");
            let has_ai = agent
                .get("features")
                .and_then(Value::as_array)
                .is_some_and(|features| features.iter().any(|item| item.as_str() == Some("ai")));
            is_online && has_ai
        })
        .filter_map(|agent| agent.get("id").cloned())
        .collect()
}

fn strip_ansi(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == 0x1B && index + 1 < bytes.len() {
            match bytes[index + 1] {
                b'[' => {
                    index += 2;
                    while index < bytes.len() && (0x30..=0x3F).contains(&bytes[index]) {
                        index += 1;
                    }
                    while index < bytes.len() && (0x20..=0x2F).contains(&bytes[index]) {
                        index += 1;
                    }
                    if index < bytes.len() && (0x40..=0x7E).contains(&bytes[index]) {
                        index += 1;
                    }
                    continue;
                }
                b']' => {
                    index += 2;
                    while index < bytes.len() {
                        if bytes[index] == 0x07 {
                            index += 1;
                            break;
                        }
                        if bytes[index] == 0x1B
                            && index + 1 < bytes.len()
                            && bytes[index + 1] == b'\\'
                        {
                            index += 2;
                            break;
                        }
                        index += 1;
                    }
                    continue;
                }
                byte if (0x40..=0x5A).contains(&byte) || (0x5C..=0x5F).contains(&byte) => {
                    index += 2;
                    continue;
                }
                _ => {}
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(output).unwrap_or_default()
}

fn extract_https_urls(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut offset = 0usize;
    while let Some(relative) = text[offset..].find("https://") {
        let start = offset + relative;
        let tail = &text[start..];
        let mut end_offset = tail.len();
        for (byte_index, character) in tail.char_indices() {
            if character.is_whitespace()
                || matches!(character, '<' | '>' | '"' | '\'' | '`')
                || (character as u32) <= 0x1F
            {
                end_offset = byte_index;
                break;
            }
        }
        let candidate = tail[..end_offset].trim_end_matches(|character: char| {
            matches!(
                character,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '\'' | '"'
            )
        });
        if candidate.len() > "https://".len() {
            urls.push(candidate.to_string());
        }
        offset = start + end_offset.max(1);
    }
    urls
}

fn parse_cursor_model_line(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let mut index = 0usize;
    let mut token_end = None;
    let mut saw_space = false;
    while index < bytes.len() {
        if bytes[index].is_ascii_whitespace() {
            if !saw_space {
                token_end = Some(index);
                saw_space = true;
            }
            index += 1;
            continue;
        }
        if saw_space
            && bytes[index] == b'-'
            && index + 1 < bytes.len()
            && bytes[index + 1].is_ascii_whitespace()
        {
            break;
        }
        if saw_space {
            return None;
        }
        index += 1;
    }
    let end_index = token_end?;
    if index >= bytes.len() || bytes[index] != b'-' {
        return None;
    }
    let candidate = &line[..end_index];
    if candidate.is_empty() || candidate.len() > 128 {
        return None;
    }
    let mut characters = candidate.chars();
    let first = characters.next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    if characters.all(|character| {
        character.is_ascii_alphanumeric()
            || matches!(character, '.' | '_' | ':' | '/' | '[' | ']' | '-')
    }) {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn tail_text(text: &str, limit: usize) -> String {
    let stripped = text.trim();
    let total = stripped.chars().count();
    if total <= limit {
        return stripped.to_string();
    }
    stripped.chars().skip(total - limit).collect()
}

fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_alloc(length: i32) -> i32 {
    let size = length.max(0) as usize;
    let mut buffer = Vec::<u8>::with_capacity(size);
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer as usize as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_dealloc(pointer: i32, length: i32) {
    let size = length.max(0) as usize;
    if pointer == 0 || size == 0 {
        return;
    }
    unsafe {
        let _ = Vec::from_raw_parts(pointer as usize as *mut u8, 0, size);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_invoke(pointer: i32, length: i32) -> i64 {
    let input_bytes = if pointer == 0 || length <= 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(pointer as usize as *const u8, length as usize) }
    };
    let envelope: Value = match serde_json::from_slice(input_bytes) {
        Ok(value) => value,
        Err(error) => {
            return write_wasm_response(&json!({
                "ok": false,
                "error": format!("解析调用参数失败：{error}")
            }));
        }
    };
    let method = envelope
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let payload = envelope.get("payload").cloned().unwrap_or(Value::Null);
    let response = match dispatch_json(method, &payload) {
        Ok(data) => json!({ "ok": true, "data": data }),
        Err(error) => json!({ "ok": false, "error": error }),
    };
    write_wasm_response(&response)
}

fn encode_wasm_response_bytes(value: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(value).unwrap_or_default();
    bytes.shrink_to_fit();
    bytes
}

fn write_wasm_response(value: &Value) -> i64 {
    let mut bytes = encode_wasm_response_bytes(value);
    let output_length = bytes.len() as u64;
    let output_pointer = bytes.as_mut_ptr() as usize as u64;
    std::mem::forget(bytes);
    ((output_pointer << 32) | (output_length & 0xFFFF_FFFF)) as i64
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const FIRST_SESSION_ID: &str = "b5a422a9-c347-43ca-ac2b-21d0c62e601d";
    const TOOL_SESSION_ID: &str = "50c7f542-5813-46dc-867b-5d82539b7524";
    const SHELL_CALL_ID: &str = "call-c0089cd8-748f-4c89-929d-16d262a879d3-0\nfc_32f798ee-bd87-9582-bca8-c42bac1a171e_0";
    const GLOB_CALL_ID: &str = "call-4885813d-1d4a-4da6-b3ac-b1bd0d7127dd-1\nfc_49fe8bca-6c2d-9a71-8f94-1fe482593c3a_0";

    fn fixture_text(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("backend")
            .join("tasknexus_ai_cursor")
            .join("fixtures")
            .join(name);
        std::fs::read_to_string(path).unwrap()
    }

    fn parse_fixture_lines(content: &str) -> (Vec<Value>, Value) {
        let mut state = dispatch_json("create_parse_state", &json!({})).unwrap();
        let mut events = Vec::new();
        for line in content.lines() {
            let response =
                dispatch_json("parse_stdout_line", &json!({ "line": line, "state": state }))
                    .unwrap();
            events.extend(response["events"].as_array().unwrap().iter().cloned());
            state = response["state"].clone();
        }
        (events, state)
    }

    fn events_of_type<'a>(events: &'a [Value], event_type: &str) -> Vec<&'a Value> {
        events
            .iter()
            .filter(|event| event.get("type").and_then(Value::as_str) == Some(event_type))
            .collect()
    }

    fn joined_text(events: &[Value], event_type: &str) -> String {
        events_of_type(events, event_type)
            .into_iter()
            .filter_map(|event| event.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn returns_exact_metadata_and_presets() {
        let metadata = dispatch_json("get_metadata", &json!({})).unwrap();
        assert_eq!(metadata["provider"], json!("cursor"));
        assert_eq!(metadata["display_name"], json!("Cursor"));
        assert_eq!(metadata["icon"], json!("icon-[ri--cursor-ai-line]"));
        assert_eq!(metadata["default_executable"], json!("cursor-agent"));
        assert_eq!(metadata["supports_native_session"], json!(true));
        assert_eq!(metadata["supports_model_override"], json!(true));
        assert_eq!(metadata["supports_dynamic_mcp"], json!(false));
        assert_eq!(metadata["secret_env_keys"], json!(["CURSOR_API_KEY"]));
        assert_eq!(metadata["auth"]["browser_login"]["flow"], json!("browser_poll"));
        assert_eq!(metadata["option_fields"][0]["key"], json!("force"));
        assert_eq!(metadata["option_fields"][0]["dangerous"], json!(true));

        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "read_only" })).unwrap(),
            json!({ "force": false })
        );
        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "workspace_edit" }))
                .unwrap(),
            json!({ "force": false })
        );
        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "auto" })).unwrap(),
            json!({ "force": true })
        );
    }

    #[test]
    fn builds_command_with_full_contract_and_rejects_mcp_and_invalid_inputs() {
        let first = dispatch_json("build_command", &json!({ "prompt": "只回复 OK" })).unwrap();
        assert_eq!(first["program"], json!("cursor-agent"));
        assert_eq!(
            first["argv"],
            json!([
                "cursor-agent",
                "-p",
                "--output-format",
                "stream-json",
                "--stream-partial-output",
                "--trust"
            ])
        );
        assert_eq!(first["stdin"], json!("只回复 OK"));
        assert_eq!(first["temp_files"], json!([]));

        let full = dispatch_json(
            "build_command",
            &json!({
                "executable": "/usr/local/bin/cursor-agent",
                "model": "claude-opus-4-8[context=1m,effort=high,fast=false]",
                "native_session_id": FIRST_SESSION_ID,
                "prompt": "--force 不是参数",
                "extra_args": ["--sandbox", "enabled"],
                "options": { "force": "true" },
                "workspace_dir": "/work",
                "extra_env": { "CUSTOM_FLAG": "1" },
                "system_prompt": "ignored",
                "allowed_tools": ["read"]
            }),
        )
        .unwrap();
        assert_eq!(
            full["argv"],
            json!([
                "/usr/local/bin/cursor-agent",
                "-p",
                "--output-format",
                "stream-json",
                "--stream-partial-output",
                "--trust",
                "--model",
                "claude-opus-4-8[context=1m,effort=high,fast=false]",
                "--resume",
                FIRST_SESSION_ID,
                "--force",
                "--sandbox",
                "enabled"
            ])
        );
        assert_eq!(full["args"].as_array().unwrap().len(), 12);
        assert_eq!(full["env"], json!({ "CUSTOM_FLAG": "1" }));

        let legacy_auto = dispatch_json(
            "build_command",
            &json!({
                "session_id": FIRST_SESSION_ID,
                "prompt": "ping",
                "execution_mode": "auto"
            }),
        )
        .unwrap();
        assert!(
            legacy_auto["args"]
                .as_array()
                .unwrap()
                .contains(&json!("--force"))
        );
        assert!(
            legacy_auto["args"]
                .as_array()
                .unwrap()
                .contains(&json!(FIRST_SESSION_ID))
        );

        let mcp_error = dispatch_json(
            "build_command",
            &json!({
                "prompt": "hi",
                "mcp_servers": [{ "name": "gat", "url": "http://x" }]
            }),
        )
        .unwrap_err();
        assert!(mcp_error.contains("暂不支持按次动态挂载 MCP 服务"));

        for invalid_payload in [
            json!({ "prompt": "hi", "options": { "force": "yolo" } }),
            json!({ "prompt": "hi", "options": "force" }),
            json!({ "prompt": "hi", "extra_args": "--force" }),
            json!({ "prompt": "hi", "native_session_id": "-1" }),
            json!({ "prompt": "hi", "native_session_id": "abc def" }),
            json!({ "prompt": "hi", "model": "--force" }),
            json!({ "prompt": "hi", "model": "auto\n--force" }),
        ] {
            assert!(dispatch_json("build_command", &invalid_payload).is_err());
        }
    }

    #[test]
    fn parses_real_cursor_fixtures_completely() {
        let (first_events, first_state) = parse_fixture_lines(&fixture_text("first_turn.jsonl"));
        assert_eq!(
            events_of_type(&first_events, "session"),
            vec![&json!({ "type": "session", "native_session_id": FIRST_SESSION_ID })]
        );
        assert_eq!(first_state["session_id"], json!(FIRST_SESSION_ID));
        assert_eq!(
            joined_text(&first_events, "thought"),
            "The user wants me to reply with exactly \"OK\"."
        );
        assert_eq!(joined_text(&first_events, "delta"), "OK");
        assert_eq!(
            events_of_type(&first_events, "message"),
            vec![&json!({ "type": "message", "text": "OK" })]
        );
        assert_eq!(
            events_of_type(&first_events, "usage"),
            vec![&json!({
                "type": "usage",
                "input_tokens": 13132 + 3328,
                "output_tokens": 26,
                "cache_read_tokens": 3328,
                "duration_ms": 7221
            })]
        );
        let finalized = dispatch_json(
            "finalize",
            &json!({ "return_code": 0, "stderr_text": "", "state": first_state }),
        )
        .unwrap();
        assert_eq!(finalized["events"], json!([]));

        let (resume_events, _) = parse_fixture_lines(&fixture_text("resume.jsonl"));
        assert_eq!(
            events_of_type(&resume_events, "session"),
            vec![&json!({ "type": "session", "native_session_id": FIRST_SESSION_ID })]
        );
        assert_eq!(joined_text(&resume_events, "delta"), "OK");

        let (tool_events, tool_state) = parse_fixture_lines(&fixture_text("tool_call.jsonl"));
        assert_eq!(
            events_of_type(&tool_events, "session"),
            vec![&json!({ "type": "session", "native_session_id": TOOL_SESSION_ID })]
        );
        let calls = events_of_type(&tool_events, "tool_call");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0]["id"], json!(SHELL_CALL_ID));
        assert_eq!(calls[0]["name"], json!("shell"));
        assert!(calls[0]["input"].get("toolCallId").is_none());
        assert_eq!(calls[1]["id"], json!(GLOB_CALL_ID));
        assert_eq!(calls[1]["name"], json!("glob"));

        let results = events_of_type(&tool_events, "tool_result");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["is_error"], json!(false));
        assert_eq!(
            results[0]["output"],
            json!("[ERROR] - (starship::print): Under a 'dumb' terminal (TERM=dumb).\n\r\n")
        );
        assert_eq!(
            joined_text(&tool_events, "delta"),
            "我来列出当前目录里的文件。\n\n刚才的输出被终端提示干扰了，我改用更直接的方式再列一次。\n\n当前目录是空的，没有文件。\n\nDONE"
        );
        assert_eq!(
            events_of_type(&tool_events, "message"),
            vec![&json!({ "type": "message", "text": "当前目录是空的，没有文件。\n\nDONE" })]
        );
        assert_eq!(
            events_of_type(&tool_events, "usage"),
            vec![&json!({
                "type": "usage",
                "input_tokens": 13615 + 36224,
                "output_tokens": 276,
                "cache_read_tokens": 36224,
                "duration_ms": 42763
            })]
        );
        let tool_final = dispatch_json(
            "finalize",
            &json!({ "return_code": 0, "stderr_text": "", "state": tool_state }),
        )
        .unwrap();
        assert_eq!(tool_final["events"], json!([]));

        let auth_stderr = fixture_text("auth_error.stderr.txt");
        let empty_state = dispatch_json("create_parse_state", &json!({})).unwrap();
        let auth_final = dispatch_json(
            "finalize",
            &json!({ "return_code": 1, "stderr_text": auth_stderr, "state": empty_state }),
        )
        .unwrap();
        assert_eq!(
            auth_final["events"],
            json!([{
                "type": "error",
                "message": "Error: Authentication required. Please run 'agent login' first, or set CURSOR_API_KEY environment variable."
            }])
        );
    }

    #[test]
    fn handles_polymorphic_tools_model_call_usage_and_assistant_content_blocks() {
        let lines = [
            json!({
                "type": "assistant",
                "message": {
                    "role": "assistant",
                    "content": [
                        { "type": "thinking", "thinking": "先检查文件" },
                        { "type": "text", "text": "读取中" }
                    ]
                },
                "session_id": "s-1",
                "timestamp_ms": 1
            })
            .to_string(),
            json!({
                "type": "tool_call",
                "subtype": "completed",
                "call_id": "c-fail",
                "tool_call": {
                    "shellToolCall": {
                        "args": { "command": "false" },
                        "result": {
                            "failure": { "exitCode": 1, "interleavedOutput": "boom" },
                            "isBackground": false
                        }
                    }
                }
            })
            .to_string(),
            json!({
                "type": "tool_call",
                "subtype": "completed",
                "call_id": "c-mcp",
                "tool_call": {
                    "mcpToolCall": {
                        "args": { "toolName": "search", "providerIdentifier": "docs", "toolCallId": "c-mcp" },
                        "result": {
                            "success": {
                                "content": [{ "text": { "text": "结果一" } }, { "text": { "text": "结果二" } }],
                                "isError": false
                            }
                        }
                    }
                }
            })
            .to_string(),
            json!({
                "type": "tool_call",
                "subtype": "completed",
                "call_id": "c-perm",
                "tool_call": {
                    "editToolCall": {
                        "args": { "path": "/etc/passwd" },
                        "result": { "writePermissionDenied": {} }
                    }
                }
            })
            .to_string(),
            json!({
                "type": "usage",
                "subtype": "model_call",
                "usage": { "inputTokens": 100, "outputTokens": 10, "cacheReadTokens": 50, "cacheWriteTokens": 5 }
            })
            .to_string(),
            json!({
                "type": "usage",
                "subtype": "model_call",
                "usage": { "inputTokens": 100, "outputTokens": 10, "cacheReadTokens": 50, "cacheWriteTokens": 5 }
            })
            .to_string(),
        ];
        let (events, state) = parse_fixture_lines(&lines.join("\n"));
        assert_eq!(joined_text(&events, "thought"), "先检查文件");
        assert_eq!(joined_text(&events, "delta"), "读取中");
        let calls = events_of_type(&events, "tool_call");
        assert_eq!(calls[1]["name"], json!("mcp:docs/search"));
        assert_eq!(calls[2]["name"], json!("edit"));
        let results = events_of_type(&events, "tool_result");
        assert_eq!(results[0]["output"], json!("boom\n(exit code 1)"));
        assert_eq!(results[0]["is_error"], json!(true));
        assert_eq!(results[1]["output"], json!("结果一\n结果二"));
        assert_eq!(results[1]["is_error"], json!(false));
        assert_eq!(results[2]["output"], json!("writePermissionDenied"));
        assert_eq!(results[2]["is_error"], json!(true));

        let finalized = dispatch_json(
            "finalize",
            &json!({ "return_code": 1, "stderr_text": "Error: connection reset", "state": state }),
        )
        .unwrap();
        assert_eq!(
            finalized["events"],
            json!([
                { "type": "usage", "input_tokens": 310, "output_tokens": 20, "cache_read_tokens": 100 },
                { "type": "error", "message": "Error: connection reset" }
            ])
        );
    }

    #[test]
    fn handles_oauth_models_module_provider_and_wasm_abi() {
        let login = dispatch_json(
            "build_auth_login_command",
            &json!({ "executable": "cursor-agent" }),
        )
        .unwrap();
        assert_eq!(
            login,
            json!({
                "argv": ["cursor-agent", "login"],
                "env": { "NO_OPEN_BROWSER": "1" },
                "use_pty": true,
                "flow": "browser_poll"
            })
        );
        assert_eq!(
            dispatch_json("build_auth_status_command", &json!({})).unwrap()["argv"],
            json!(["cursor-agent", "status", "--format", "json"])
        );
        assert_eq!(
            dispatch_json("build_auth_logout_command", &json!({})).unwrap()["argv"],
            json!(["cursor-agent", "logout"])
        );
        let parsed_auth = dispatch_json(
            "parse_auth_output",
            &json!({ "output": "Open https://cursor.com/loginDeepControl?uuid=123.\n" }),
        )
        .unwrap();
        assert_eq!(
            parsed_auth["auth_url"],
            json!("https://cursor.com/loginDeepControl?uuid=123")
        );
        let status = dispatch_json(
            "parse_auth_status",
            &json!({
                "return_code": 0,
                "stdout": r#"{"status":"authenticated","isAuthenticated":true,"userInfo":{"email":"dev@example.com"}}"#,
                "stderr": ""
            }),
        )
        .unwrap();
        assert_eq!(status["logged_in"], json!(true));
        assert_eq!(status["account"], json!("dev@example.com"));

        assert_eq!(
            dispatch_json("build_models_command", &json!({})).unwrap()["argv"],
            json!(["cursor-agent", "--list-models"])
        );
        let models = dispatch_json(
            "parse_models_output",
            &json!({
                "stdout": "Available models\n\x1b[1mauto\x1b[0m - Auto\nclaude-4-sonnet - Claude 4 Sonnet\nauto - Auto\nTip: use --model"
            }),
        )
        .unwrap();
        assert_eq!(models["models"], json!(["auto", "claude-4-sonnet"]));

        let catalog = dispatch_json("get_module_catalog", &json!({ "cli_version": "1.2.3" })).unwrap();
        assert!(catalog.is_array());
        assert_eq!(catalog[0]["id"], json!("ai.cursor"));
        assert_eq!(catalog[0]["default_version"], json!("1.2.3"));

        let specs = dispatch_json(
            "get_module_specs",
            &json!({ "agent": { "features": ["ai"] }, "cli_version": "1.2.3" }),
        )
        .unwrap();
        assert_eq!(specs[0]["version"], json!("1.2.3"));
        let empty_specs = dispatch_json(
            "get_module_specs",
            &json!({ "agent": { "features": ["build"] }, "cli_version": "1.2.3" }),
        )
        .unwrap();
        assert_eq!(empty_specs, json!([]));

        let set_result = dispatch_json(
            "set_module_version",
            &json!({ "module_id": "ai.cursor", "version": "1.2.3" }),
        )
        .unwrap();
        assert_eq!(set_result["version"], json!("1.2.3"));
        assert!(
            dispatch_json(
                "set_module_version",
                &json!({ "module_id": "ai.unknown", "version": "1.2.3" })
            )
            .is_err()
        );
        assert!(
            dispatch_json(
                "set_module_version",
                &json!({ "module_id": "ai.cursor", "version": "bad version!" })
            )
            .is_err()
        );

        let after_save = dispatch_json(
            "config_after_save",
            &json!({
                "config": { "cli_version": "1.2.3" },
                "agents": [
                    { "id": 1, "status": "ONLINE", "features": ["ai"] },
                    { "id": 2, "status": "OFFLINE", "features": ["ai"] }
                ]
            }),
        )
        .unwrap();
        assert_eq!(after_save["trigger_sync_agent_ids"], json!([1]));

        let encoded = encode_wasm_response_bytes(&json!({ "ok": true, "data": 123 }));
        assert_eq!(encoded.capacity(), encoded.len());
        assert!(!encoded.is_empty());
    }

    #[test]
    fn handles_flush_deduplication_tail_completion_and_error_results() {
        let retry_lines = [
            json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Hel" }] }, "session_id": "s-1", "timestamp_ms": 1 }).to_string(),
            json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "lo" }] }, "session_id": "s-1", "timestamp_ms": 2 }).to_string(),
            json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Hello" }] }, "session_id": "s-1", "timestamp_ms": 3 }).to_string(),
            json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": " again" }] }, "session_id": "s-1", "timestamp_ms": 4 }).to_string(),
        ]
        .join("\n");
        let (retry_events, _) = parse_fixture_lines(&retry_lines);
        assert_eq!(joined_text(&retry_events, "delta"), "Hello again");

        let tail_lines = [
            json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Hel" }] }, "session_id": "s-1", "timestamp_ms": 1 }).to_string(),
            json!({ "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Hello" }] }, "session_id": "s-1" }).to_string(),
        ]
        .join("\n");
        let (tail_events, _) = parse_fixture_lines(&tail_lines);
        let deltas: Vec<&str> = events_of_type(&tail_events, "delta")
            .into_iter()
            .filter_map(|event| event["text"].as_str())
            .collect();
        assert_eq!(deltas, vec!["Hel", "lo"]);

        let error_line = json!({
            "type": "result",
            "subtype": "error",
            "is_error": true,
            "result": "Usage limit reached",
            "session_id": "s-err",
            "duration_ms": 12
        })
        .to_string();
        let (error_events, error_state) = parse_fixture_lines(&error_line);
        assert_eq!(
            events_of_type(&error_events, "error"),
            vec![&json!({ "type": "error", "message": "Usage limit reached" })]
        );
        assert_eq!(
            events_of_type(&error_events, "usage"),
            vec![&json!({ "type": "usage", "duration_ms": 12 })]
        );
        let finalized = dispatch_json(
            "finalize",
            &json!({ "return_code": 1, "stderr_text": "boom", "state": error_state }),
        )
        .unwrap();
        assert_eq!(finalized["events"], json!([]));

        let (unparseable_events, _) = parse_fixture_lines("\nnot json\n{broken\n[1,2]\n{\"type\":\"unknown\"}");
        assert!(unparseable_events.is_empty());
    }
}
