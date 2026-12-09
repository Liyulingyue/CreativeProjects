# Agent 与技能

## 工具

### 基础工具（技能关闭时也一直可用）

| 工具 | 作用 |
|---|---|
| `list_directory` | 列目录 |
| `read_file` | 读文本/文档 |
| `find_files` | 按文件名找 |
| `search_content` | 按内容搜（FTS） |
| `semantic_search` | 按语义找（embedding） |
| `file_info` | 大小、时间、类型 |
| `search_images` | 以文搜图 |
| `find_similar_images` | 找相似图片 |
| `submit_plan` | 提交待审批的整理计划 |

### 技能工具（总开关打开后）

| 工具 | 风险 | 作用 |
|---|---|---|
| `write_file` | 低 | 写入文件（覆盖前留版本） |
| `create_folder` | 低 | 新建文件夹 |
| `move_file` | 中 | 移动/重命名 |
| `delete_file` | 高 | 移到回收站 |
| `copy_file` | 中 | 复制 |
| `run_command` | 高 | 在沙箱里执行 bash 命令 |
| `read_skill` | 安全 | 读 SKILL.md / 资源 |
| `list_skill_files` | 安全 | 列技能资源 |

`read_skill` / `list_skill_files` 是 always-on，不对用户显示开关。

### 直接执行与仅计划

每个技能工具都有「模型可见」和「直接执行」两个开关：

- 可见：模型能看见这个工具
- 直接执行：模型可以立即调用；关掉后只能通过 `submit_plan` 提交计划，等用户批准

删除默认走回收站。

---

## 内置技能

| ID | 名称 | 默认 |
|---|---|---|
| `organize` | 整理文件 | 开 |
| `deduplicate` | 去重清理 | 开 |
| `summarize` | 内容摘要 | 开 |
| `find_old` | 旧文件搜寻 | 关 |

内置技能只能开关，不能编辑或删除。

启用技能后，技能的 `instruction` 会注入 system prompt（总长度上限 8000 字符）。

---

## 自定义技能

### Inline 技能

通过 `POST /api/skills` 创建：

```json
{
  "id": "my_skill",
  "label": "我的技能",
  "description": "一句话说明",
  "instruction": "模型应该遵循的方法论"
}
```

### 文件技能 / ZIP

目录结构：

```
data/.simplefilemanager/skills/my_skill/
├── SKILL.md          # 必须，第一行 # 标题会成为技能名称
└── notes.txt         # 可选资源
```

导入：

```bash
# ZIP（必须包含 SKILL.md）
curl -X POST "$SFM_SERVER/api/skills/import/zip" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -F "file=@my_skill.zip" \
  -F "skill_id=my_skill"

# 多个文件（包含 SKILL.md）
curl -X POST "$SFM_SERVER/api/skills/import/files" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -F "files=@SKILL.md" \
  -F "files=@notes.txt" \
  -F "skill_id=my_skill"
```

资源接口：

```
GET    /api/skills/{id}/files
GET    /api/skills/{id}/files/{path}
PUT    /api/skills/{id}/files/{path}      {"content":"..."}
DELETE /api/skills/{id}/files/{path}
POST   /api/skills/{id}/files             multipart files
GET    /api/skills/{id}/download/{path}
```

限制：单文件在线编辑 4 MB，技能包 50 MB / 200 个文件。

---

## 流式与停止

`POST /api/agent/chat/stream` 是真正的 SSE 流：

| 事件 | 内容 |
|---|---|
| `meta` | `steps_max` |
| `step` | 第几步 |
| `reasoning` | 思考增量 |
| `token` | 回答增量 |
| `tool_start` | 开始调工具 |
| `tool` | 工具结果 |
| `done` | 完整回答、计划、步数 |
| `error` | 错误 |

停止：

```
POST /api/agent/chat/abort
{"session_id":"...","content":"已经收到的半截文字"}
```

服务端会设置取消标记，停止上游流，并把已生成的部分保存为 assistant 消息。

---

## 上下文

- 按 token 估算（中文按字，英文按 4 字符 ≈ 1 token）
- 超出 `MAX_CONTEXT_TOKENS - 4096` 时，把较早的一半对话压成「工作记忆摘要」
- 单次工具结果最多 8000 字符，超出返回 `{truncated:true, preview:"..."}`

---

## Bash 沙箱

`run_command` 用 bubblewrap 运行：

- 存储根挂载在 `/storage`，可读写
- `/storage/.simplefilemanager/`（数据库、auth、设置）被 tmpfs 遮住
- `data/.simplefilemanager/skills/` 只读挂载到 `/skills`
- 网络被 unshare
- 环境变量清空
- 超时、CPU、文件大小、地址空间都有上限
- 输出最多 64 KB

Ubuntu 24.04 需要让 bwrap 能创建 user namespace。仓库里带了窄 profile：

```bash
sudo apt install bubblewrap
sudo cp deploy/apparmor.d/bwrap /etc/apparmor.d/bwrap
sudo apparmor_parser -r /etc/apparmor.d/bwrap
```

没有 bwrap 或 profile 时，`run_command` 会返回明确的错误，不会退化成无沙箱执行。

计划里的 `run` 动作也走同一个沙箱。
