"""Cursor CLI（cursor-agent）适配器（只依赖标准库，契约见底座 docs/RUNTIME_CONTRACT.md 第 1 节）。

实测版本：cursor-agent 2026.09.02-c22c1a3（Windows 录制）；Linux 2026.12.04-3564be9 已核对 --help 与输出格式代码。

命令：
    cursor-agent -p --output-format stream-json --stream-partial-output --trust
                 [--model <m>] [--resume <chatId>] [--force] [extra_args...]
prompt 通过 stdin 传入：没有位置参数且 stdin 不是 TTY 时，CLI 读完整个 stdin 并 trim 后作为 prompt（已实测）。
``--trust`` 是 headless 模式的必需参数：工作目录未被信任时，CLI 不带它会直接以退出码 1 结束（Workspace Trust Required）。
"""

from __future__ import annotations

import copy
import json
import re
from typing import Any

PROVIDER_KEY = "cursor"
SERVICE_NAME = f"ai.provider.{PROVIDER_KEY}"
DISPLAY_NAME = "Cursor CLI"
DEFAULT_EXECUTABLE = "cursor-agent"
STDERR_TAIL_CHARS = 2000

BASE_ARGS = ("-p", "--output-format", "stream-json", "--stream-partial-output", "--trust")
FORCE_FLAG = "--force"

# --resume 的取值：真实会话 ID 是 UUID。"-1"、"-2" 这类值会被 CLI 解释成“第 N 个最近会话”，
# 并发运行时会串会话，因此必须拒绝以 "-" 开头的值。
_SESSION_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$")
_TRUE_STRINGS = ("1", "true", "yes", "on")
_FALSE_STRINGS = ("", "0", "false", "no", "off")
_ANSI_RE = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]")
_HTTPS_URL_RE = re.compile(r"https://[^\s<>\"'`\x00-\x1f]+")

# 工具参数里只对 CLI 内部有用、在界面上是噪音的字段。
_NOISY_ARG_KEYS = frozenset(
    {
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
    }
)
# 工具结果里按顺序优先取作输出文本的字段。
_RESULT_TEXT_KEYS = ("interleavedOutput", "content", "output", "text", "error", "reason", "message")
# 工具结果里与结果分支（success / failure / error ...）并列的元数据字段。
_RESULT_META_KEYS = frozenset({"isBackground", "sandboxPolicy", "terminalsFolder", "pid"})

_METADATA: dict[str, Any] = {
    "provider": PROVIDER_KEY,
    "display_name": DISPLAY_NAME,
    "icon": "icon-[ri--cursor-ai-line]",
    "default_executable": DEFAULT_EXECUTABLE,
    "supports_native_session": True,
    "supports_model_override": True,
    "supports_dynamic_mcp": False,
    "supported_presets": {
        "execution_mode": ["read_only", "workspace_edit", "auto"],
    },
    "suggested_models": [
        "auto",
        "composer-2.5",
        "claude-sonnet-5-thinking-high",
        "claude-opus-5-5-high",
        "gpt-5.3-codex",
    ],
    "credential_fields": [
        {
            "key": "CURSOR_API_KEY",
            "label": "API Key",
            "type": "secret",
            "placeholder": "key_...",
            "description": "留空则使用 Runner HOME 中的 CLI 登录态。",
        },
    ],
    "secret_env_keys": ["CURSOR_API_KEY"],
    "auth": {
        "modes": ["browser_oauth", "api_key"],
        "default_mode": "browser_oauth",
        "browser_login": {
            "supported": True,
            "flow": "browser_poll",
            "label": "Cursor 账号浏览器登录",
            "description": "在 Runner 容器中运行 cursor-agent login（NO_OPEN_BROWSER=1），打开授权链接确认登录后会自动完成凭证写入。",
            "input_placeholder": "",
            "supports_status": True,
            "supports_logout": True,
            "options": [],
        },
    },
    "option_fields": [
        {
            "key": "force",
            "label": "自动允许所有命令",
            "type": "bool",
            "scope": "runtime",
            "default": False,
            "dangerous": True,
            "description": (
                "对应 --force（别名 --yolo，Run Everything）：除明确拒绝的命令外，Agent 不经确认执行任意 shell 命令、"
                "修改任意文件。只应在隔离的 Runner 中使用。"
            ),
        }
    ],
}


def _tail(text: str, limit: int = STDERR_TAIL_CHARS) -> str:
    stripped = str(text or "").strip()
    if len(stripped) <= limit:
        return stripped
    return stripped[-limit:]


def _string_list(value: Any, field_name: str) -> list[str]:
    if value in (None, ""):
        return []
    if not isinstance(value, (list, tuple)):
        raise ValueError(f"{field_name} 必须是字符串列表。")
    return [str(item) for item in value]


def _strict_bool(value: Any, field_name: str) -> bool:
    if value is None or isinstance(value, bool):
        return bool(value)
    if isinstance(value, int) and value in (0, 1):
        return bool(value)
    if isinstance(value, str):
        lowered = value.strip().lower()
        if lowered in _TRUE_STRINGS:
            return True
        if lowered in _FALSE_STRINGS:
            return False
    raise ValueError(f"{field_name} 必须是布尔值。")


def _int_or_none(value: Any) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, float):
        return int(value)
    if isinstance(value, str) and value.strip().isdigit():
        return int(value.strip())
    return None


def _dumps(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False)


def _message_text(payload: dict) -> str:
    message = payload.get("message")
    if not isinstance(message, dict):
        return ""
    content = message.get("content")
    if isinstance(content, str):
        return content
    if not isinstance(content, list):
        return ""
    parts: list[str] = []
    for block in content:
        if isinstance(block, dict) and block.get("type") == "text":
            parts.append(str(block.get("text") or ""))
    return "".join(parts)


def _tool_name(kind: str, args: dict) -> str:
    if kind == "mcpToolCall":
        tool = str(args.get("toolName") or args.get("name") or "").strip()
        server = str(args.get("providerIdentifier") or args.get("serverIdentifier") or "").strip()
        if tool and server:
            return f"mcp:{server}/{tool}"
        return f"mcp:{tool}" if tool else "mcp"
    if kind.endswith("ToolCall") and len(kind) > len("ToolCall"):
        return kind[: -len("ToolCall")]
    return kind or "tool"


def _tool_input(args: Any) -> Any:
    if not isinstance(args, dict):
        return args if args is not None else {}
    return {key: value for key, value in args.items() if key not in _NOISY_ARG_KEYS}


def _text_from_result_value(value: Any) -> str:
    if isinstance(value, str):
        return value
    if not isinstance(value, dict):
        return _dumps(value)
    for key in _RESULT_TEXT_KEYS:
        text = value.get(key)
        if isinstance(text, str) and text:
            return text
        if key == "content" and isinstance(text, list):
            # MCP 结果：[{"text": {"text": "..."}}, ...]
            parts = []
            for item in text:
                inner = item.get("text") if isinstance(item, dict) else None
                if isinstance(inner, dict) and isinstance(inner.get("text"), str):
                    parts.append(inner["text"])
                elif isinstance(inner, str):
                    parts.append(inner)
                else:
                    parts.append(_dumps(item))
            if parts:
                return "\n".join(parts)
    stdout = value.get("stdout")
    stderr = value.get("stderr")
    if isinstance(stdout, str) or isinstance(stderr, str) or "interleavedOutput" in value:
        # shell 类结果：输出为空就是空字符串，不再把整个结果对象当作输出。
        return "\n".join(part for part in (stdout, stderr) if isinstance(part, str) and part)
    return _dumps(value)


def _tool_result(result: Any) -> tuple[str, bool]:
    """把 tool_call.completed 里的 result 转成 (输出文本, 是否出错)。"""
    if not isinstance(result, dict) or not result:
        return ("", False)
    branches = [(key, value) for key, value in result.items() if key not in _RESULT_META_KEYS]
    if not branches:
        return (_dumps(result), False)
    case, value = branches[0]
    if case == "success":
        is_error = isinstance(value, dict) and bool(value.get("isError"))
        output = _text_from_result_value(value)
        return (output, is_error)
    output = _text_from_result_value(value)
    if case == "failure" and isinstance(value, dict):
        exit_code = value.get("exitCode")
        if exit_code not in (None, "", 0):
            output = f"{output}\n(exit code {exit_code})" if output else f"exit code {exit_code}"
    elif output == "{}" or not output:
        output = case
    return (output, True)


class CursorProvider:
    """无状态 Provider，解析状态保存在 ``create_parse_state()`` 返回的 dict 中。"""

    def get_metadata(self) -> dict:
        return copy.deepcopy(_METADATA)

    def resolve_presets(self, presets: dict) -> dict:
        resolved: dict[str, Any] = {}
        execution_mode = str(presets.get("execution_mode") or "").strip()
        if execution_mode in ("read_only", "workspace_edit"):
            resolved["force"] = False
        elif execution_mode == "auto":
            resolved["force"] = True
        return resolved

    def create_parse_state(self) -> dict:
        return {
            "session_id": "",
            "error_emitted": False,
            "usage_emitted": False,
            # 当前 flush 段内已经输出过的增量文本（用于丢弃 CLI 随后补发的整段 assistant 消息）
            "segment_text": "",
            "segment_deltas": 0,
            # 最近一次工具调用之后的正文，作为最后一段回答
            "answer_text": "",
            "text_emitted": False,
            "pending_separator": False,
            "thought_emitted": False,
            "pending_thought_separator": False,
            "started_tool_ids": [],
            "model_call_usage": {},
        }

    def build_version_command(self, executable: str) -> list[str]:
        return [str(executable or DEFAULT_EXECUTABLE), "--version"]

    def build_auth_login_command(self, executable: str, login_options: dict | None = None) -> dict:
        return {
            "argv": [str(executable or DEFAULT_EXECUTABLE), "login"],
            "env": {"NO_OPEN_BROWSER": "1"},
            "use_pty": True,
            "flow": "browser_poll",
        }

    def parse_auth_output(self, output: str) -> dict:
        cleaned = _ANSI_RE.sub("", str(output or ""))
        auth_url = ""
        for match in _HTTPS_URL_RE.finditer(cleaned):
            candidate = match.group(0).rstrip(".,;:!?)]}'\"")
            if "cursor.com" in candidate or not auth_url:
                auth_url = candidate
                if "cursor.com" in candidate:
                    break
        return {
            "auth_url": auth_url,
            "user_code": "",
            "needs_input": False,
            "input_prompt": "",
            "hint": "在浏览器中确认 Cursor 登录后，本页面会自动检测完成，无需手动回填授权码。",
        }

    def build_auth_status_command(self, executable: str) -> list[str]:
        return [str(executable or DEFAULT_EXECUTABLE), "status", "--format", "json"]

    def parse_auth_status(self, return_code: int, stdout: str, stderr: str) -> dict:
        cleaned = _ANSI_RE.sub("", str(stdout or "")).strip()
        try:
            payload = json.loads(cleaned) if cleaned else {}
        except ValueError:
            payload = {}
        if isinstance(payload, dict) and payload:
            logged_in = bool(payload.get("isAuthenticated")) or str(payload.get("status") or "").lower() == "authenticated"
            user_info = payload.get("userInfo") if isinstance(payload.get("userInfo"), dict) else {}
            account = str(user_info.get("email") or user_info.get("name") or "").strip()
            return {
                "logged_in": logged_in,
                "auth_method": "browser_oauth" if logged_in else "none",
                "account": account,
                "detail": str(payload.get("status") or ""),
                "error": "",
            }
        detail = _ANSI_RE.sub("", f"{stdout or ''}\n{stderr or ''}").strip()[:300]
        return {
            "logged_in": return_code == 0 and "logged in" in detail.lower(),
            "auth_method": "browser_oauth" if return_code == 0 else "none",
            "account": "",
            "detail": detail,
            "error": "",
        }

    def build_auth_logout_command(self, executable: str) -> list[str]:
        return [str(executable or DEFAULT_EXECUTABLE), "logout"]

    def build_list_models_command(self, executable: str) -> list[str]:
        return [str(executable or DEFAULT_EXECUTABLE), "--list-models"]

    def parse_models_output(self, stdout: str, stderr: str = "") -> list[str]:
        cleaned = re.sub(r"\x1b\[[0-9;]*[A-Za-z]", "", stdout or "")
        models: list[str] = []
        for raw_line in cleaned.splitlines():
            line = raw_line.strip()
            if not line or line.lower().startswith(("available", "tip:", "loading", "error:")):
                continue
            match = re.match(r"^([A-Za-z0-9][A-Za-z0-9._:/\[\]-]{0,127})\s+-\s+", line)
            if match:
                models.append(match.group(1))
        return list(dict.fromkeys(models))

    def build_command(self, request: dict) -> dict:
        prompt = str(request.get("prompt") or "")
        executable = str(request.get("executable") or "").strip() or DEFAULT_EXECUTABLE
        model = str(request.get("model") or "").strip()
        session_id = str(request.get("native_session_id") or "").strip()
        extra_args = _string_list(request.get("extra_args"), "extra_args")
        options = request.get("options") or {}
        if not isinstance(options, dict):
            raise ValueError("options 必须是对象。")
        force = _strict_bool(options.get("force", False), "force")

        if model and (model.startswith("-") or any(ch in model for ch in "\r\n\x00")):
            raise ValueError(f"不支持的 Cursor 模型名：{model!r}")
        if session_id and not _SESSION_ID_RE.match(session_id):
            raise ValueError(f"非法的 Cursor 会话 ID：{session_id!r}")

        if request.get("mcp_servers"):
            raise ValueError(f"{DISPLAY_NAME} 暂不支持按次动态挂载 MCP 服务。")
        argv = [executable, *BASE_ARGS]
        if model:
            argv += ["--model", model]
        if session_id:
            argv += ["--resume", session_id]
        if force:
            argv.append(FORCE_FLAG)
        argv += extra_args
        return {"argv": argv, "stdin": prompt}

    # ------------------------------------------------------------------ parse

    def parse_stdout_line(self, line: str, state: dict) -> list[dict]:
        try:
            text = str(line or "").strip()
            if not text:
                return []
            payload = json.loads(text)
        except (TypeError, ValueError):
            return []
        if not isinstance(payload, dict):
            return []
        try:
            return self._dispatch(payload, state)
        except Exception:  # noqa: BLE001 - 契约要求无法解析的行返回 []
            return []

    def finalize(self, return_code: int, stderr_text: str, state: dict) -> list[dict]:
        events: list[dict] = []
        if not state.get("usage_emitted"):
            usage_event = self._usage_event(state.get("model_call_usage") or {}, None)
            if usage_event:
                state["usage_emitted"] = True
                events.append(usage_event)
        if return_code != 0 and not state.get("error_emitted"):
            message = _tail(stderr_text) or f"{DISPLAY_NAME} 进程异常退出（退出码 {return_code}）。"
            state["error_emitted"] = True
            events.append({"type": "error", "message": message})
        return events

    # --------------------------------------------------------------- helpers

    def _dispatch(self, payload: dict, state: dict) -> list[dict]:
        event_type = payload.get("type")
        if event_type == "system":
            if payload.get("subtype") == "init":
                return self._session_event(payload.get("session_id"), state)
            return []
        if event_type == "assistant":
            return self._handle_assistant(payload, state)
        if event_type == "thinking":
            return self._handle_thinking(payload, state)
        if event_type == "tool_call":
            return self._handle_tool_call(payload, state)
        if event_type == "usage":
            self._accumulate_model_call_usage(payload, state)
            return []
        if event_type == "result":
            return self._handle_result(payload, state)
        return []

    @staticmethod
    def _session_event(session_id: Any, state: dict) -> list[dict]:
        value = str(session_id or "").strip()
        if not value or state.get("session_id"):
            return []
        state["session_id"] = value
        return [{"type": "session", "native_session_id": value}]

    def _emit_text(self, text: str, state: dict) -> dict:
        state["segment_text"] = str(state.get("segment_text") or "") + text
        state["segment_deltas"] = int(state.get("segment_deltas") or 0) + 1
        state["answer_text"] = str(state.get("answer_text") or "") + text
        if state.get("pending_separator"):
            state["pending_separator"] = False
            text = "\n\n" + text
        state["text_emitted"] = True
        return {"type": "delta", "text": text}

    @staticmethod
    def _reset_segment(state: dict) -> None:
        state["segment_text"] = ""
        state["segment_deltas"] = 0

    def _handle_assistant(self, payload: dict, state: dict) -> list[dict]:
        events = self._session_event(payload.get("session_id"), state)
        text = _message_text(payload)
        # --stream-partial-output 时，每个增量都是一条带 timestamp_ms 的 assistant 消息；
        # CLI 在工具调用前 / 模型调用结束 / 运行结束时还会把整段文本再发一次（flush）：
        # 工具调用前与模型调用结束的 flush 带 model_call_id，运行结束的 flush 不带 timestamp_ms。
        # 重试前的 flush 只带 timestamp_ms，靠“与本段已输出文本完全相同”识别。
        segment = str(state.get("segment_text") or "")
        is_flush = "timestamp_ms" not in payload or bool(payload.get("model_call_id"))
        if not is_flush and segment and int(state.get("segment_deltas") or 0) >= 2 and text == segment:
            is_flush = True
        if not is_flush:
            if text:
                events.append(self._emit_text(text, state))
            return events
        # flush：本段没有流式输出过（未开 partial 输出）时，它就是正文；否则只补发缺失的尾部。
        remainder = text
        if segment:
            remainder = text[len(segment):] if text.startswith(segment) else ""
        if remainder:
            events.append(self._emit_text(remainder, state))
        self._reset_segment(state)
        return events

    def _handle_thinking(self, payload: dict, state: dict) -> list[dict]:
        subtype = payload.get("subtype")
        if subtype == "completed":
            if state.get("thought_emitted"):
                state["pending_thought_separator"] = True
            return []
        if subtype != "delta":
            return []
        text = str(payload.get("text") or "")
        if not text:
            return []
        if state.get("pending_thought_separator"):
            state["pending_thought_separator"] = False
            text = "\n\n" + text
        state["thought_emitted"] = True
        return [{"type": "thought", "text": text}]

    def _handle_tool_call(self, payload: dict, state: dict) -> list[dict]:
        subtype = payload.get("subtype")
        tool_call = payload.get("tool_call")
        if not isinstance(tool_call, dict):
            return []
        call_id = str(payload.get("call_id") or tool_call.get("toolCallId") or "")
        kind = ""
        body: dict = {}
        for key, value in tool_call.items():
            if key.endswith("ToolCall") and isinstance(value, dict):
                kind, body = key, value
                break
        args = body.get("args") if isinstance(body.get("args"), dict) else {}
        started = state.setdefault("started_tool_ids", [])
        events: list[dict] = []

        if subtype == "started" or (subtype == "completed" and call_id not in started):
            if call_id not in started:
                started.append(call_id)
                # 工具调用之后的正文是新的一段，最后一段回答从这里重新开始。
                self._reset_segment(state)
                state["answer_text"] = ""
                if state.get("text_emitted"):
                    state["pending_separator"] = True
                events.append(
                    {
                        "type": "tool_call",
                        "id": call_id,
                        "name": _tool_name(kind, args),
                        "input": _tool_input(args),
                    }
                )
        if subtype == "completed":
            output, is_error = _tool_result(body.get("result"))
            events.append({"type": "tool_result", "id": call_id, "output": output, "is_error": is_error})
        return events

    @staticmethod
    def _accumulate_model_call_usage(payload: dict, state: dict) -> None:
        if payload.get("subtype") != "model_call":
            return
        usage = payload.get("usage")
        if not isinstance(usage, dict):
            return
        total = state.setdefault("model_call_usage", {})
        for key in ("inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens"):
            value = _int_or_none(usage.get(key))
            if value is not None:
                total[key] = int(total.get(key) or 0) + value

    def _handle_result(self, payload: dict, state: dict) -> list[dict]:
        events = self._session_event(payload.get("session_id"), state)
        subtype = str(payload.get("subtype") or "")
        is_error = bool(payload.get("is_error")) or subtype.startswith("error")
        result_text = payload.get("result")
        if is_error:
            message = result_text.strip() if isinstance(result_text, str) else ""
            if not message:
                message = f"{DISPLAY_NAME} 运行失败（{subtype or 'error'}）。"
            state["error_emitted"] = True
            events.append({"type": "error", "message": message})
        else:
            # result 是整轮全部正文直接拼接（段与段之间没有分隔），最后一段回答取最近一次工具调用之后的正文。
            answer = str(state.get("answer_text") or "")
            if not answer and isinstance(result_text, str):
                answer = result_text
            if answer:
                events.append({"type": "message", "text": answer})

        usage = payload.get("usage") if isinstance(payload.get("usage"), dict) else None
        usage_event = self._usage_event(usage or state.get("model_call_usage") or {}, payload.get("duration_ms"))
        if usage_event:
            state["usage_emitted"] = True
            events.append(usage_event)
        return events

    @staticmethod
    def _usage_event(usage: dict, duration_ms: Any) -> dict | None:
        event: dict[str, Any] = {}
        input_tokens = _int_or_none(usage.get("inputTokens"))
        cache_read = _int_or_none(usage.get("cacheReadTokens"))
        cache_write = _int_or_none(usage.get("cacheWriteTokens"))
        output_tokens = _int_or_none(usage.get("outputTokens"))
        if input_tokens is not None or cache_read is not None or cache_write is not None:
            # CLI 的 inputTokens 已扣除缓存读写（max(input - cacheRead - cacheWrite, 0)），
            # 契约的 input_tokens 是全部输入，因此加回缓存读写。
            event["input_tokens"] = (input_tokens or 0) + (cache_read or 0) + (cache_write or 0)
        if output_tokens is not None:
            event["output_tokens"] = output_tokens
        if cache_read is not None:
            event["cache_read_tokens"] = cache_read
        duration = _int_or_none(duration_ms)
        if duration is not None:
            event["duration_ms"] = duration
        if not event:
            return None
        return {"type": "usage", **event}
