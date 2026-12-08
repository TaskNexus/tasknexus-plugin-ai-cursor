# tasknexus-plugin-ai-cursor

TaskNexus AI 底座插件（`ai` 2.x）的 Cursor CLI（`cursor-agent`）厂商插件。纯后端，没有前端工程，也没有数据库迁移。

- 插件 ID：`ai_cursor`
- 服务名：`ai.provider.cursor`（底座通过 `list_services("ai.provider.")` 发现）
- 契约：底座仓库 `docs/RUNTIME_CONTRACT.md` 第 1 节
- 实测版本：cursor-agent 2026.09.02-c22c1a3（Windows 录制）；Linux 2026.12.04-3564be9 已核对 `--help` 与输出格式

本插件只负责把一次运行请求翻译成命令行、把 CLI 的 stdout 翻译成底座事件；进程的启动、`cwd`、`HOME`、环境变量、超时与取消都由底座 / Runner 处理。

## 命令

```text
cursor-agent -p --output-format stream-json --stream-partial-output --trust \
             [--model <模型>] [--resume <会话 ID>] [--force] [全局 extra_args...]
```

- prompt 通过 **stdin** 传入：没有位置参数且 stdin 不是 TTY 时，CLI 读完整个 stdin、去掉首尾空白后作为 prompt（已实测）。因此 `extra_args` 里不能放位置参数，否则它会被当作 prompt，stdin 被忽略。
- `--stream-partial-output` 让正文按增量输出（只能和 `-p --output-format stream-json` 一起用）。
- `--trust`：**headless 模式必需**。工作目录没有被信任过时，不带 `--trust`（或 `--force`）CLI 会直接以退出码 1 结束并提示 `Workspace Trust Required`。`--trust` 只把当前工作目录记为可信（写入 `$HOME/.cursor/projects/<目录>/`），不放开命令审批。
- `--model` 只在请求带模型时传入，取值见 `cursor-agent models`（如 `auto`、`composer-2.5`、`claude-sonnet-5-thinking-high`），也接受 `'claude-opus-4-8[context=1m,effort=high]'` 这类带参数的写法。以 `-` 开头的模型名会被拒绝（`ValueError`）。
- 版本检测：`cursor-agent --version`（输出如 `2026.12.04-3564be9`）。

事件映射：

| CLI 输出 | 底座事件 |
| :-- | :-- |
| `system` / `init` 的 `session_id` | `session` |
| `assistant`（带 `timestamp_ms`、不带 `model_call_id`，即增量） | `delta` |
| `assistant`（整段 flush：带 `model_call_id`，或不带 `timestamp_ms`） | 丢弃；本段没有增量时才作为 `delta` |
| `thinking` / `delta` | `thought`（思考块之间补 `\n\n`） |
| `tool_call` / `started` | `tool_call`（`name` 取 `<kind>ToolCall` 去掉后缀，如 `shell`、`glob`、`read`；MCP 为 `mcp:<服务>/<工具>`） |
| `tool_call` / `completed` 的 `result` | `tool_result`（`success` 以外的分支，如 `failure`、`rejected`、`error`、`*PermissionDenied`，都是 `is_error=true`） |
| `result` | `message`（最近一次工具调用之后的正文） |
| `result` 的 `usage` / `duration_ms` | `usage` |
| `usage` / `model_call`（2026.12 起） | 只在没有 `result` 时（进程中途失败）汇总成 `usage` |

- `--stream-partial-output` 下 CLI 会把每段正文发两次：先逐个增量，再在工具调用前（以及 2026.12 起每次模型调用结束时）和运行结束时把整段再发一次。插件按 `model_call_id` / `timestamp_ms` 区分并丢弃整段 flush；重试前的 flush 只带 `timestamp_ms`，靠“与本段已输出的增量完全相同”识别。
- `result.result` 是整轮全部正文直接拼接（段与段之间没有分隔），不符合契约里“最后一段回答”的口径，因此 `message` 由插件自己记录的最后一段正文生成。多段正文的 `delta` 之间补 `\n\n`。
- `usage.input_tokens` 是全部输入（`inputTokens + cacheReadTokens + cacheWriteTokens`；CLI 的 `inputTokens` 已扣除缓存读写），`cache_read_tokens` 是其中命中缓存的部分。CLI 不报告费用，没有 `cost_usd`。
- 出错时 CLI 不输出 `result`，只把错误写到 stderr 并以退出码 1 结束；`finalize` 返回 stderr 末尾作为 `error`。

## 续聊

`supports_native_session = true`。首轮从 `system/init` 取 `session_id`（UUID），续聊时传 `--resume <session_id>`（已实测：续聊后 `session_id` 不变，模型记得上一轮内容）。

- 不使用 `--continue` 和 `cursor-agent resume`：它们只能续“最近一次”会话，并发时会串。
- `--resume` 的值如果是 `-1`、`-2` 这类，CLI 会把它当作“第 N 个最近会话”；插件只接受以字母或数字开头的 ID，其余抛 `ValueError`。
- 会话保存在 `$HOME/.cursor/` 下，续聊必须使用首轮相同的 `HOME` 和工作目录；底座在首轮后锁定二者。

## 选项与危险选项

| 选项 | 类型 | 默认 | 说明 |
| :-- | :-- | :-- | :-- |
| `force` | bool | `false` | **危险**。对应 `--force`（别名 `--yolo`，Run Everything）：除明确拒绝的命令外，Agent 不经确认执行任意 shell 命令、修改任意文件 |

- `force` 只能在全局配置中设置，项目级无法设置任何选项。取值只接受布尔值（或 `"true"` / `"false"` / `0` / `1` 等），其他值抛 `ValueError`。
- 不开 `force` 时，实测只读 shell 命令（`Get-ChildItem`）可以执行；需要审批的命令在 headless 模式下如何处理以 CLI 为准。
- 其他参数通过全局 `extra_args` 传入，例如只读模式 `["--mode", "ask"]` / `["--mode", "plan"]`、沙箱 `["--sandbox", "enabled"]`、自动批准 MCP `["--approve-mcps"]`。

## 凭证

`secret_env_keys`（项目级允许覆写的密钥）：`CURSOR_API_KEY`。

不使用 API Key 时，进入 Runner 容器后以该 Agent 的 `HOME` 登录一次：

```bash
docker exec -it -u agent -e HOME=/data/home/<agent_id> -e NO_OPEN_BROWSER=1 <runner 容器> cursor-agent login
# 在本机浏览器打开输出的链接完成授权；然后确认：
docker exec -u agent -e HOME=/data/home/<agent_id> <runner 容器> cursor-agent status
```

凭证保存在 `<home_dir>/.config/cursor/auth.json`，各 Agent 互相隔离。未登录且没有 `CURSOR_API_KEY` 时，CLI 以退出码 1 结束，stderr 为 `Error: Authentication required. Please run 'agent login' first, or set CURSOR_API_KEY environment variable.`。

## MCP 配置位置

底座不再管理 MCP。MCP 服务器在 Cursor 自己的配置里设置：

- 用户级：`<home_dir>/.cursor/mcp.json`。
- 项目级：工作目录下的 `.cursor/mcp.json`。

headless 模式下未批准的 MCP 服务器不会加载，需要时在全局 `extra_args` 里加 `--approve-mcps`。`home_dir` 默认是 `/data/home/<agent_id>`。

## 开发与测试

测试只依赖标准库，可以脱离宿主运行：

```bash
cd backend
python -m unittest tasknexus_ai_cursor.tests -v
```

`backend/tasknexus_ai_cursor/fixtures/` 下是真实 CLI 输出（录制方式见该目录的 `README.md`）。CLI 升级后应在 Runner 中重新录制并跑一遍测试。

打包：

```bash
python ops/plugins/build_plugin.py tasknexus-plugin-ai-cursor --strict-imports
```
