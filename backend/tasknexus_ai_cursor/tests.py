"""Cursor CLI Provider 测试。

只导入 provider，可脱离宿主运行：在 backend 目录执行
    python -m unittest tasknexus_ai_cursor.tests -v
fixtures/*.jsonl 是 cursor-agent 2026.09.02-c22c1a3 的真实 stdout，fixtures/auth_error.stderr.txt 是
2026.12.04-3564be9 在 Linux 容器中未登录时的真实 stderr；其余用例中的单行 JSON 按 CLI 源码中的输出结构构造。
"""

import json
import unittest
from pathlib import Path

from .provider import SERVICE_NAME, CursorProvider

FIXTURES = Path(__file__).resolve().parent / "fixtures"
FIRST_SESSION_ID = "b5a422a9-c347-43ca-ac2b-21d0c62e601d"
TOOL_SESSION_ID = "50c7f542-5813-46dc-867b-5d82539b7524"
SHELL_CALL_ID = "call-c0089cd8-748f-4c89-929d-16d262a879d3-0\nfc_32f798ee-bd87-9582-bca8-c42bac1a171e_0"
GLOB_CALL_ID = "call-4885813d-1d4a-4da6-b3ac-b1bd0d7127dd-1\nfc_49fe8bca-6c2d-9a71-8f94-1fe482593c3a_0"
RECORD_CWD = "C:\\Users\\Administrator\\.kiro\\crew\\scratch\\e7383503\\cli-fixtures\\cursor\\cwd"
BASE = ["cursor-agent", "-p", "--output-format", "stream-json", "--stream-partial-output", "--trust"]


def _request(**overrides):
    request = {
        "prompt": "只回复 OK",
        "executable": "cursor-agent",
        "model": "",
        "native_session_id": "",
        "extra_args": [],
        "options": {},
    }
    request.update(overrides)
    return request


def _parse_lines(lines, provider=None, state=None):
    provider = provider or CursorProvider()
    state = state if state is not None else provider.create_parse_state()
    events = []
    for line in lines:
        events.extend(provider.parse_stdout_line(line, state))
    return events, state


def _parse_fixture(name):
    return _parse_lines((FIXTURES / name).read_text(encoding="utf-8").splitlines())


def _of(events, event_type):
    return [event for event in events if event["type"] == event_type]


def _joined(events, event_type):
    return "".join(event["text"] for event in _of(events, event_type))


def _assistant(text, **extra):
    payload = {"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}, "session_id": "s-1"}
    payload.update(extra)
    return json.dumps(payload, ensure_ascii=False)


def _delta(text):
    return _assistant(text, timestamp_ms=1)


def _tool_line(subtype, call_id, kind, args, result=None):
    body = {"args": args}
    if result is not None:
        body["result"] = result
    return json.dumps({
        "type": "tool_call",
        "subtype": subtype,
        "call_id": call_id,
        "tool_call": {kind: body, "toolCallId": call_id},
        "model_call_id": "m-1",
        "session_id": "s-1",
        "timestamp_ms": 1,
    }, ensure_ascii=False)


class MetadataTests(unittest.TestCase):
    def test_service_name(self):
        self.assertEqual(SERVICE_NAME, "ai.provider.cursor")

    def test_metadata_fields(self):
        metadata = CursorProvider().get_metadata()
        self.assertEqual(metadata["provider"], "cursor")
        self.assertEqual(metadata["display_name"], "Cursor CLI")
        self.assertEqual(metadata["icon"], "icon-[ri--cursor-ai-line]")
        self.assertEqual(metadata["default_executable"], "cursor-agent")
        self.assertTrue(metadata["supports_native_session"])
        self.assertTrue(metadata["supports_model_override"])
        self.assertIn("auto", metadata["suggested_models"])
        self.assertEqual(metadata["secret_env_keys"], ["CURSOR_API_KEY"])
        self.assertEqual(
            {field["key"]: field["type"] for field in metadata["credential_fields"]},
            {"CURSOR_API_KEY": "secret"},
        )
        self.assertEqual(len(metadata["option_fields"]), 1)
        field = metadata["option_fields"][0]
        self.assertEqual(field["key"], "force")
        self.assertEqual(field["type"], "bool")
        self.assertEqual(field["scope"], "runtime")
        self.assertIs(field["default"], False)
        self.assertEqual(metadata["supported_presets"], {"execution_mode": ["read_only", "workspace_edit", "auto"]})
        provider = CursorProvider()
        self.assertEqual(provider.resolve_presets({"execution_mode": "read_only"}), {"force": False})
        self.assertEqual(provider.resolve_presets({"execution_mode": "workspace_edit"}), {"force": False})
        self.assertEqual(provider.resolve_presets({"execution_mode": "auto"}), {"force": True})
        self.assertIs(field["dangerous"], True)

    def test_metadata_is_a_copy(self):
        provider = CursorProvider()
        provider.get_metadata()["option_fields"].clear()
        self.assertEqual(len(provider.get_metadata()["option_fields"]), 1)

    def test_version_command(self):
        self.assertEqual(
            CursorProvider().build_version_command("/usr/local/bin/cursor-agent"),
            ["/usr/local/bin/cursor-agent", "--version"],
        )
        self.assertEqual(CursorProvider().build_version_command(""), ["cursor-agent", "--version"])


class BuildCommandTests(unittest.TestCase):
    def test_first_turn(self):
        command = CursorProvider().build_command(_request())
        self.assertEqual(command["argv"], BASE)
        self.assertEqual(command["stdin"], "只回复 OK")

    def test_prompt_never_in_argv(self):
        command = CursorProvider().build_command(_request(prompt="--force 不是参数"))
        self.assertNotIn("--force 不是参数", command["argv"])
        self.assertNotIn("--force", command["argv"])
        self.assertEqual(command["stdin"], "--force 不是参数")

    def test_resume_model_force_and_extra_args_order(self):
        command = CursorProvider().build_command(
            _request(
                executable="/usr/local/bin/cursor-agent",
                model="claude-opus-4-8[context=1m,effort=high,fast=false]",
                native_session_id=FIRST_SESSION_ID,
                extra_args=["--sandbox", "enabled"],
                options={"force": True},
            )
        )
        self.assertEqual(
            command["argv"],
            ["/usr/local/bin/cursor-agent"]
            + BASE[1:]
            + [
                "--model",
                "claude-opus-4-8[context=1m,effort=high,fast=false]",
                "--resume",
                FIRST_SESSION_ID,
                "--force",
                "--sandbox",
                "enabled",
            ],
        )

    def test_resume_only(self):
        command = CursorProvider().build_command(_request(native_session_id=f"  {FIRST_SESSION_ID} "))
        self.assertEqual(command["argv"], BASE + ["--resume", FIRST_SESSION_ID])

    def test_force_off_values_are_not_passed(self):
        provider = CursorProvider()
        for value in (False, None, 0, "", "false", "0", "off"):
            command = provider.build_command(_request(options={"force": value}))
            self.assertNotIn("--force", command["argv"], value)
            self.assertNotIn("--yolo", command["argv"], value)

    def test_force_on_string(self):
        command = CursorProvider().build_command(_request(options={"force": "true"}))
        self.assertEqual(command["argv"], BASE + ["--force"])

    def test_invalid_options_rejected(self):
        provider = CursorProvider()
        invalid = [
            {"options": {"force": "yolo"}},
            {"options": {"force": 2}},
            {"options": {"force": [True]}},
            {"options": "force"},
            {"extra_args": "--force"},
            {"native_session_id": "-1"},
            {"native_session_id": "--continue"},
            {"native_session_id": "abc def"},
            {"model": "--force"},
            {"model": "auto\n--force"},
        ]
        for overrides in invalid:
            with self.assertRaises(ValueError, msg=repr(overrides)):
                provider.build_command(_request(**overrides))

    def test_empty_executable_falls_back_to_default(self):
        command = CursorProvider().build_command(_request(executable="  "))
        self.assertEqual(command["argv"][0], "cursor-agent")


class FixtureParseTests(unittest.TestCase):
    def test_first_turn(self):
        events, state = _parse_fixture("first_turn.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": FIRST_SESSION_ID}])
        self.assertEqual(state["session_id"], FIRST_SESSION_ID)
        self.assertEqual(_joined(events, "thought"), "The user wants me to reply with exactly \"OK\".")
        # 结束时 CLI 会把整段文本再发一次（不带 timestamp_ms），不能重复输出。
        self.assertEqual([event["text"] for event in _of(events, "delta")], ["OK"])
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "OK"}])
        self.assertEqual(_of(events, "error"), [])
        self.assertEqual(
            _of(events, "usage"),
            [{"type": "usage", "input_tokens": 13132 + 3328, "output_tokens": 26, "cache_read_tokens": 3328, "duration_ms": 7221}],
        )
        self.assertEqual(CursorProvider().finalize(0, "", state), [])

    def test_resume_keeps_session(self):
        events, _ = _parse_fixture("resume.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": FIRST_SESSION_ID}])
        self.assertEqual(_joined(events, "thought"), "The user asked me to reply with exactly \"OK\" last time.")
        self.assertEqual(_joined(events, "delta"), "OK")
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "OK"}])
        usage = _of(events, "usage")[0]
        self.assertEqual(usage["input_tokens"], 12199 + 3328)
        self.assertEqual(usage["cache_read_tokens"], 3328)
        self.assertEqual(usage["output_tokens"], 26)

    def test_tool_call(self):
        events, state = _parse_fixture("tool_call.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": TOOL_SESSION_ID}])

        calls = _of(events, "tool_call")
        self.assertEqual([(call["id"], call["name"]) for call in calls], [(SHELL_CALL_ID, "shell"), (GLOB_CALL_ID, "glob")])
        shell_input = calls[0]["input"]
        self.assertEqual(shell_input["command"], "Get-ChildItem -Force | Select-Object Mode, Length, Name")
        self.assertEqual(shell_input["description"], "List files in current directory")
        for noisy in ("toolCallId", "conversationId", "requestId", "parsingResult"):
            self.assertNotIn(noisy, shell_input)
        self.assertEqual(calls[1]["input"], {"targetDirectory": RECORD_CWD, "globPattern": "*"})

        results = _of(events, "tool_result")
        self.assertEqual([(result["id"], result["is_error"]) for result in results], [(SHELL_CALL_ID, False), (GLOB_CALL_ID, False)])
        self.assertEqual(results[0]["output"], "[ERROR] - (starship::print): Under a 'dumb' terminal (TERM=dumb).\n\r\n")
        glob_output = json.loads(results[1]["output"])
        self.assertEqual(glob_output["files"], [])
        self.assertEqual(glob_output["totalFiles"], 0)

        # 每段正文只输出一次（工具调用前和结束时的整段 flush 被丢弃），段与段之间补 "\n\n"。
        self.assertEqual(
            _joined(events, "delta"),
            "我来列出当前目录里的文件。\n\n刚才的输出被终端提示干扰了，我改用更直接的方式再列一次。\n\n当前目录是空的，没有文件。\n\nDONE",
        )
        # result.result 是三段正文直接拼接；message 只取最后一段。
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "当前目录是空的，没有文件。\n\nDONE"}])
        # 三个思考块之间补 "\n\n"（第三块里的 "\n\n" 是模型自己的输出）。
        self.assertEqual(
            _joined(events, "thought"),
            "The user wants me to list files in the current directory using a tool, then reply DONE."
            "\n\nThe output didn't show files clearly - maybe starship error and empty directory, "
            "or Get-ChildItem output was swallowed.\n\nTrying dir or ls instead."
            "\n\nThe glob found 0 files. Let me try listing with dir /a or ls -la via shell to confirm."
            "\n\nThe directory is empty. I will reply DONE.",
        )

        ordered = [event["type"] for event in events if event["type"] in ("tool_call", "tool_result", "message")]
        self.assertEqual(ordered, ["tool_call", "tool_result", "tool_call", "tool_result", "message"])
        self.assertEqual(
            _of(events, "usage"),
            [{"type": "usage", "input_tokens": 13615 + 36224, "output_tokens": 276, "cache_read_tokens": 36224, "duration_ms": 42763}],
        )
        self.assertEqual(CursorProvider().finalize(0, "", state), [])

    def test_auth_error_stderr(self):
        provider = CursorProvider()
        state = provider.create_parse_state()
        stderr = (FIXTURES / "auth_error.stderr.txt").read_text(encoding="utf-8")
        self.assertEqual(
            provider.finalize(1, stderr, state),
            [{"type": "error", "message": "Error: Authentication required. Please run 'agent login' first, or set CURSOR_API_KEY environment variable."}],
        )


class LineParseTests(unittest.TestCase):
    def test_unparseable_lines_return_empty(self):
        provider = CursorProvider()
        state = provider.create_parse_state()
        for line in [
            "",
            "   ",
            "not json",
            "{broken",
            "[1, 2]",
            "42",
            "null",
            '{"type": "unknown"}',
            '{"type": "assistant", "message": null}',
            '{"type": "assistant", "message": {"content": 5}}',
            '{"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "hi"}]}}',
            '{"type": "thinking", "subtype": "delta"}',
            '{"type": "thinking", "subtype": "completed"}',
            '{"type": "tool_call", "subtype": "started", "tool_call": "oops"}',
            '{"type": "usage", "subtype": "model_call", "usage": "oops"}',
            '{"type": "retry", "subtype": "starting", "attempt": 1}',
            '{"type": "connection", "subtype": "reconnecting", "attempt": 1}',
            '{"type": "interaction_query", "subtype": "request", "query_type": "webSearchRequestQuery"}',
            '{"type": "system", "subtype": "task_notification", "task_id": "t"}',
        ]:
            self.assertEqual(provider.parse_stdout_line(line, state), [], line)
        self.assertEqual(provider.parse_stdout_line(None, state), [])

    def test_without_partial_output_flushes_become_text(self):
        # 不开 --stream-partial-output 时只有整段 flush：工具调用前（带 model_call_id）和结束时（不带 timestamp_ms）。
        events, _ = _parse_lines([
            _assistant("第一段", timestamp_ms=1, model_call_id="m-1"),
            _tool_line("started", "c-1", "readToolCall", {"path": "a.txt"}),
            _tool_line("completed", "c-1", "readToolCall", {"path": "a.txt"}, {"success": {"path": "a.txt", "content": "hello", "totalLines": 1}}),
            _assistant("第二段"),
            json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": "第一段第二段", "session_id": "s-1"}),
        ])
        self.assertEqual(_joined(events, "delta"), "第一段\n\n第二段")
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "第二段"}])
        self.assertEqual(_of(events, "tool_result"), [{"type": "tool_result", "id": "c-1", "output": "hello", "is_error": False}])

    def test_retry_flush_with_timestamp_is_not_duplicated(self):
        events, _ = _parse_lines([_delta("Hel"), _delta("lo"), _delta("Hello"), _delta(" again")])
        self.assertEqual(_joined(events, "delta"), "Hello again")

    def test_flush_with_missing_tail_emits_remainder(self):
        events, _ = _parse_lines([_delta("Hel"), _assistant("Hello")])
        self.assertEqual([event["text"] for event in _of(events, "delta")], ["Hel", "lo"])

    def test_session_emitted_once_and_from_result_when_init_missing(self):
        init = json.dumps({"type": "system", "subtype": "init", "session_id": "s-1"})
        result = json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": "", "session_id": "s-2"})
        events, _ = _parse_lines([init, init, result])
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": "s-1"}])
        events, _ = _parse_lines([json.dumps({"type": "result", "subtype": "success", "result": "ok", "session_id": "s-9"})])
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": "s-9"}])
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "ok"}])

    def test_completed_without_started_emits_call_and_result(self):
        events, _ = _parse_lines([
            _tool_line("completed", "c-2", "lsToolCall", {"path": "."}, {"success": {"directoryTreeRoot": {"absPath": "/w"}}}),
        ])
        self.assertEqual([event["type"] for event in events], ["tool_call", "tool_result"])
        self.assertEqual(events[0], {"type": "tool_call", "id": "c-2", "name": "ls", "input": {"path": "."}})
        self.assertEqual(json.loads(events[1]["output"]), {"directoryTreeRoot": {"absPath": "/w"}})

    def test_tool_errors(self):
        events, _ = _parse_lines([
            _tool_line("completed", "c-fail", "shellToolCall", {"command": "false"}, {
                "failure": {"command": "false", "exitCode": 1, "stdout": "", "stderr": "boom", "interleavedOutput": "boom"},
                "isBackground": False,
            }),
            _tool_line("completed", "c-rej", "shellToolCall", {"command": "rm -rf x"}, {
                "rejected": {"command": "rm -rf x", "reason": "Command requires approval", "isReadonly": False},
            }),
            _tool_line("completed", "c-perm", "editToolCall", {"path": "/etc/passwd"}, {"writePermissionDenied": {}}),
        ])
        results = {event["id"]: event for event in _of(events, "tool_result")}
        self.assertEqual(results["c-fail"], {"type": "tool_result", "id": "c-fail", "output": "boom\n(exit code 1)", "is_error": True})
        self.assertEqual(results["c-rej"]["output"], "Command requires approval")
        self.assertTrue(results["c-rej"]["is_error"])
        self.assertEqual(results["c-perm"]["output"], "writePermissionDenied")
        self.assertTrue(results["c-perm"]["is_error"])

    def test_shell_success_without_output(self):
        events, _ = _parse_lines([
            _tool_line("completed", "c-3", "shellToolCall", {"command": "true"}, {
                "success": {"command": "true", "exitCode": 0, "stdout": "", "stderr": "", "interleavedOutput": ""},
            }),
        ])
        self.assertEqual(_of(events, "tool_result"), [{"type": "tool_result", "id": "c-3", "output": "", "is_error": False}])

    def test_mcp_tool(self):
        args = {"name": "docs-search", "toolName": "search", "providerIdentifier": "docs", "args": {"q": "x"}, "toolCallId": "c-4"}
        events, _ = _parse_lines([
            _tool_line("started", "c-4", "mcpToolCall", args),
            _tool_line("completed", "c-4", "mcpToolCall", args, {
                "success": {"content": [{"text": {"text": "结果一"}}, {"text": {"text": "结果二"}}], "isError": False},
            }),
            _tool_line("completed", "c-5", "mcpToolCall", args, {"success": {"content": [{"text": {"text": "坏了"}}], "isError": True}}),
            _tool_line("completed", "c-6", "mcpToolCall", args, {"error": {"error": "server crashed"}}),
        ])
        calls = _of(events, "tool_call")
        self.assertEqual(calls[0]["name"], "mcp:docs/search")
        self.assertNotIn("toolCallId", calls[0]["input"])
        self.assertEqual(len(calls), 3)
        results = {event["id"]: event for event in _of(events, "tool_result")}
        self.assertEqual(results["c-4"]["output"], "结果一\n结果二")
        self.assertFalse(results["c-4"]["is_error"])
        self.assertTrue(results["c-5"]["is_error"])
        self.assertEqual(results["c-6"]["output"], "server crashed")
        self.assertTrue(results["c-6"]["is_error"])

    def test_model_call_usage_used_when_result_missing(self):
        provider = CursorProvider()
        line = json.dumps({
            "type": "usage",
            "subtype": "model_call",
            "model_call_id": "m-1",
            "usage": {"inputTokens": 100, "outputTokens": 10, "cacheReadTokens": 50, "cacheWriteTokens": 5},
            "session_id": "s-1",
        })
        events, state = _parse_lines([line, line], provider)
        self.assertEqual(events, [])
        finalized = provider.finalize(1, "Error: connection reset", state)
        self.assertEqual(finalized[0], {"type": "usage", "input_tokens": 310, "output_tokens": 20, "cache_read_tokens": 100})
        self.assertEqual(finalized[1], {"type": "error", "message": "Error: connection reset"})
        self.assertEqual(provider.finalize(1, "again", state), [])

    def test_result_usage_wins_over_model_call_usage(self):
        provider = CursorProvider()
        events, state = _parse_lines([
            json.dumps({"type": "usage", "subtype": "model_call", "usage": {"inputTokens": 1, "outputTokens": 1, "cacheReadTokens": 0, "cacheWriteTokens": 0}}),
            json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": "x", "duration_ms": 9,
                        "usage": {"inputTokens": 7, "outputTokens": 3, "cacheReadTokens": 2, "cacheWriteTokens": 1}}),
        ], provider)
        self.assertEqual(_of(events, "usage"), [{"type": "usage", "input_tokens": 10, "output_tokens": 3, "cache_read_tokens": 2, "duration_ms": 9}])
        self.assertEqual(provider.finalize(0, "", state), [])

    def test_error_result(self):
        provider = CursorProvider()
        state = provider.create_parse_state()
        events = provider.parse_stdout_line(json.dumps({
            "type": "result", "subtype": "error", "is_error": True, "result": "Usage limit reached", "session_id": "s-err", "duration_ms": 12,
        }), state)
        self.assertEqual(_of(events, "error"), [{"type": "error", "message": "Usage limit reached"}])
        self.assertEqual(_of(events, "message"), [])
        self.assertEqual(_of(events, "usage"), [{"type": "usage", "duration_ms": 12}])
        # 已经产生过 error，非零退出码不再重复报错。
        self.assertEqual(provider.finalize(1, "boom", state), [])


class FinalizeTests(unittest.TestCase):
    def test_success_returns_nothing(self):
        provider = CursorProvider()
        self.assertEqual(provider.finalize(0, "warning on stderr", provider.create_parse_state()), [])

    def test_non_zero_exit_uses_stderr_tail(self):
        provider = CursorProvider()
        stderr = "x" * 5000 + "Workspace Trust Required"
        events = provider.finalize(1, stderr, provider.create_parse_state())
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["type"], "error")
        self.assertTrue(events[0]["message"].endswith("Workspace Trust Required"))
        self.assertLessEqual(len(events[0]["message"]), 2000)

    def test_non_zero_exit_without_stderr(self):
        provider = CursorProvider()
        events = provider.finalize(137, "", provider.create_parse_state())
        self.assertEqual(events[0]["type"], "error")
        self.assertIn("137", events[0]["message"])


    def test_dynamic_mcp_rejected_cleanly(self):
        provider = CursorProvider()
        self.assertFalse(provider.get_metadata()["supports_dynamic_mcp"])
        with self.assertRaises(ValueError):
            provider.build_command({"prompt": "hi", "mcp_servers": [{"name": "gat", "url": "http://x"}]})


class ListModelsTests(unittest.TestCase):
    def test_build_list_models_command_and_parse_output(self):
        provider = CursorProvider()
        self.assertEqual(provider.build_list_models_command(""), ["cursor-agent", "--list-models"])
        stdout = "\n".join([
            "Available models",
            "",
            "\x1b[1mauto\x1b[0m - Auto",
            "claude-4-sonnet - Claude 4 Sonnet  (current)",
            "gpt-5.2 - GPT-5.2  (default)",
            "auto - Auto",
            "Tip: use --model to select a model",
        ])
        self.assertEqual(
            provider.parse_models_output(stdout),
            ["auto", "claude-4-sonnet", "gpt-5.2"],
        )


class AuthTests(unittest.TestCase):
    def test_auth_commands_and_parsers(self):
        provider = CursorProvider()
        auth = provider.get_metadata()["auth"]
        self.assertEqual(auth["browser_login"]["flow"], "browser_poll")
        self.assertEqual(
            provider.build_auth_login_command("cursor-agent"),
            {"argv": ["cursor-agent", "login"], "env": {"NO_OPEN_BROWSER": "1"}, "use_pty": True, "flow": "browser_poll"},
        )
        self.assertEqual(provider.build_auth_status_command("cursor-agent"), ["cursor-agent", "status", "--format", "json"])
        self.assertEqual(provider.build_auth_logout_command("cursor-agent"), ["cursor-agent", "logout"])
        parsed = provider.parse_auth_output(
            "Waiting for browser authentication...\nOpen a browser and navigate to this link: https://cursor.com/loginDeepControl?uuid=123\n"
        )
        self.assertEqual(parsed["auth_url"], "https://cursor.com/loginDeepControl?uuid=123")
        self.assertFalse(parsed["needs_input"])
        status = provider.parse_auth_status(
            0,
            json.dumps({"status": "authenticated", "isAuthenticated": True, "userInfo": {"email": "dev@example.com"}}),
            "",
        )
        self.assertTrue(status["logged_in"])
        self.assertEqual(status["account"], "dev@example.com")


class ModuleProviderTests(unittest.TestCase):
    def test_set_module_version_and_after_save(self):
        import importlib
        import sys
        import types
        from unittest import mock

        stored = {}

        class FakeRecord:
            def __init__(self, config):
                self.config = config

        class FakeManager:
            def filter(self, plugin_id):
                record = FakeRecord(dict(stored[plugin_id])) if plugin_id in stored else None
                return mock.Mock(first=lambda: record)

            def update_or_create(self, plugin_id, defaults):
                stored[plugin_id] = dict(defaults["config"])
                return FakeRecord(dict(stored[plugin_id])), True

        fake_models = types.ModuleType("plugin_system.models")
        fake_models.PluginGlobalConfig = types.SimpleNamespace(objects=FakeManager())
        fake_modules = mock.Mock()
        fake_modules.list_agents.return_value = [
            {"id": 1, "status": "ONLINE", "features": ["ai"]},
            {"id": 2, "status": "OFFLINE", "features": ["ai"]},
        ]
        fake_services = types.ModuleType("plugin_system.sdk.services")
        fake_services.get_service = lambda name: fake_modules if name == "client_agent.modules" else None

        patches = {
            "plugin_system.models": fake_models,
            "plugin_system.sdk.services": fake_services,
        }
        stubbed_base = "plugin_system.base" not in sys.modules
        if stubbed_base:
            class FakeHandler:
                def normalize_config(self, value):
                    return dict(value)

            fake_base = types.ModuleType("plugin_system.base")
            fake_base.PluginGlobalConfigHandler = FakeHandler
            fake_base.TaskNexusPlugin = object
            patches["plugin_system"] = types.ModuleType("plugin_system")
            patches["plugin_system.base"] = fake_base
            patches["plugin_system.sdk"] = types.ModuleType("plugin_system.sdk")

        module_name = f"{__package__}.plugin"
        try:
            with mock.patch.dict(sys.modules, patches):
                plugin_module = importlib.import_module(module_name)
                provider = plugin_module.CursorModuleProvider()
                self.assertEqual(provider.set_module_version(plugin_module.MODULE_ID, "1.2.3"), "1.2.3")
                self.assertEqual(stored[plugin_module.PLUGIN_ID], {"cli_version": "1.2.3"})
                self.assertEqual(plugin_module.load_cli_version(), "1.2.3")
                fake_modules.list_agents.assert_called_once_with(feature="ai")
                fake_modules.trigger_sync.assert_called_once_with(1)

                fake_modules.trigger_sync.reset_mock()
                self.assertEqual(provider.set_module_version(plugin_module.MODULE_ID, ""), "")
                self.assertEqual(stored[plugin_module.PLUGIN_ID], {"cli_version": ""})
                fake_modules.trigger_sync.assert_called_once_with(1)

                with self.assertRaises(ValueError):
                    provider.set_module_version("ai.unknown", "1.2.3")
                with self.assertRaises(ValueError):
                    provider.set_module_version(plugin_module.MODULE_ID, "bad version!")
        finally:
            if stubbed_base:
                sys.modules.pop(module_name, None)


if __name__ == "__main__":
    unittest.main()
