# Cursor CLI 输出录制

## 真实输出（cursor-agent 2026.09.02-c22c1a3，Windows 开发机）

以空目录为 cwd、prompt 通过 stdin 传入、默认模型（账户默认，init 里报告为 Grok 4.6 Extra High Fast）、不带 `--force` 录制。Windows 上的 `cursor-agent.ps1` 包装脚本无法可靠转发管道 stdin，录制时直接运行同版本目录里的 `node.exe index.js`（与包装脚本做的事相同）。

| 文件 | 命令 | stdin |
| :-- | :-- | :-- |
| `first_turn.jsonl` | `cursor-agent -p --output-format stream-json --stream-partial-output --trust` | `Reply with exactly: OK` |
| `resume.jsonl` | 同上 + `--resume b5a422a9-c347-43ca-ac2b-21d0c62e601d` | `What exact text did I ask you to reply with last time? Answer in under 8 words.` |
| `tool_call.jsonl` | 同 `first_turn.jsonl`（新会话） | `Use a tool to list the files in the current directory, then reply DONE.` |

三次运行退出码均为 0，stderr 为空。`tool_call.jsonl` 里 shell 工具的输出是开发机 PowerShell 配置里 starship 的报错（`TERM=dumb`），属于真实输出，原样保留。

这三份输出确认了：

- `system/init` 的 `session_id` 是会话 ID；`--resume <session_id>` 按 ID 续聊，续聊后 `session_id` 不变，模型记得上一轮内容；
- `--stream-partial-output` 下每个正文增量是一条带 `timestamp_ms` 的 `assistant` 消息；CLI 在工具调用前会把整段文本再发一次（带 `model_call_id`），运行结束时再发一次（不带 `timestamp_ms`）；
- 思考以 `thinking/delta`、`thinking/completed` 输出；工具以 `tool_call/started`、`tool_call/completed` 输出，结果在 `tool_call.<kind>ToolCall.result` 中；
- `result.result` 是整轮全部正文直接拼接（段间没有分隔）；`result.usage` 的 `inputTokens` 已扣除 `cacheReadTokens` / `cacheWriteTokens`。

脱敏：检查过全部输出，没有密钥、邮箱或账户 ID（`apiKeySource` 只是来源标记 `env`），未做替换；`cwd` 路径、会话 ID、请求 ID 保持原样。

## 真实失败输出（cursor-agent 2026.12.04-3564be9，Linux 临时容器）

`auth_error.stderr.txt`：在 `node:22-bookworm-slim` 临时容器里按 Runner 的方式（uid 10001、空白环境、`HOME=/data/home/cursor-main`、cwd `/data/workspaces/1`）运行 `cursor-agent -p --output-format stream-json --stream-partial-output --trust`，未登录、无 `CURSOR_API_KEY`。退出码 1，stdout 为空，stderr 即该文件内容。

## 来自源码（未单独录制）

`tests.py` 中的以下单行 JSON 不是录制结果，而是按 CLI 打包代码（2026.09.02 与 2026.12.04 两版）里 stream-json 输出函数的结构构造：`tool_call` 的失败 / 拒绝 / MCP 结果、`usage/model_call`（2026.12.04 新增）、重试前的整段 flush。CLI 升级后，建议在 Runner 中以相同 prompt 重新录制并替换本目录的文件。
