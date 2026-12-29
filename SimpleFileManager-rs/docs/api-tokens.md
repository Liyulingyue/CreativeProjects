# API Token 与调用说明

这套网盘没有单独的 CLI 工具，也不需要：**所有能力都是 HTTP API**。调用方只需要拿到
`服务器地址 + token`，按下面的说明发请求即可。

> 服务器地址里的 IP 取决于所在网络（换路由器 / 重连 DHCP 后可能变化）。部署机建议在路由器上
> 绑定 DHCP 保留地址，或给这台机器设主机名，用 `http://<主机名>:16084` 访问。

---

## 1. 先登录，拿一个会话 token

API token 不能凭空创建，先用自己的账号登录：

```bash
export SFM_SERVER=http://<主机>:<端口>
export SFM_USER=admin
read -s SFM_PASSWORD          # 输入密码，不留在 shell 历史里
SESSION=$(curl -s -X POST "$SFM_SERVER/api/auth/login" \
  -H 'Content-Type: application/json' \
  -d "{\"username\":\"$SFM_USER\",\"password\":\"$SFM_PASSWORD\"}" \
  | jq -r .token)
```

返回：

```json
{
  "token": "……",
  "requires_auth": true,
  "username": "admin",
  "role": "admin"
}
```

这个会话 token 默认 **7 天**有效，适合临时脚本；长期集成请创建下面的 API token。

---

## 2. 创建 API token

**在页面上签发**：设置 → 安全 → 「API Token（给脚本用）」→ 签发新 token，选好权限和有效期，
默认「单次可见」：创建后明文只显示一次，复制走即可（想要以后还能查看，
把「明文可见性」选成「多次可见」，见第 5 节）。

**用接口签发**：

```bash
curl -s -X POST "$SFM_SERVER/api/auth/tokens" \
  -H "Authorization: Bearer $SESSION" \
  -H 'Content-Type: application/json' \
  -d '{
    "name": "backup-script",
    "scopes": ["read"],
    "expires_days": 365
  }' | jq
```

返回（**`token` 只出现这一次**）：

```json
{
  "id": "……",
  "name": "backup-script",
  "prefix": "sfm_ab12cd34",
  "scopes": ["read"],
  "created_at": 1796700000,
  "expires_at": 1828236000,
  "token": "sfm_……",
  "warning": "这个 token 只显示一次，请现在保存。"
}
```

字段说明：

| 字段 | 说明 |
|---|---|
| `name` | 给调用方看的名字，例如 `backup-script`、`nas-sync` |
| `scopes` | `read` / `write` / `admin`；默认 `read` |
| `expires_days` | 有效天数；`0` 表示永不过期；上限 3650 天；默认 365 |

### scope 规则

| scope | 能做什么 |
|---|---|
| `read` | 浏览、读取、预览、下载、搜索 |
| `write` | 在 `read` 基础上增加上传、新建、移动、复制、删除 |
| `admin` | 管理操作（用户、共享链接、设置、索引、OCR、日报等）——**只对会话有效，对 key 无效** |

- `write` 隐含 `read`
- `admin` 隐含 `write` 和 `read`
- 只有管理员账号能创建 `admin` scope
- **一把 key 永远不是管理员**：即使签发时带了 `admin` scope，它也进不了用户、
  密钥、设置这些管理接口。key 是对账号的一次委托，委托不能反过来给自己
  发一把更宽的 key——否则"窄 key"这件事就没有意义了。管理操作请用网页登录。
- **低权限 token 不能创建高权限 token**（`read` token 不能再签发 `write` token）

### 签发之后还能改

scope 以前是签发时就定死的：一把只读的 key 想要变成可读写，只能重签一把
新的，再把所有用到旧密钥的地方都换掉。现在可以随时改，改完立刻生效，
**密钥本身不用换**（scope 是每次请求现从库里读的）：

```bash
# 改一把 key 的读/写
POST /api/auth/tokens/{id}/scopes
{"scopes": ["read", "write"]}

# 收窄成只读
POST /api/auth/tokens/{id}/scopes
{"scopes": ["read"]}
```

页面上在「可见范围」展开后的第一栏：「这把 key 能写吗」——只读 / 可读写。

### 两道闸门

一把 key 能不能写东西，要**两道闸门都开着**：

| | 是什么 | 在哪改 |
|---|---|---|
| **scope** | 这把 key 有没有写的能力（有写就含读） | 「这把 key 能写吗」，随时可改 |
| **密钥权限** | 就算某个目录写着可写，它最多也只能做到这里 | 「密钥权限（上限）」，随时可改 |

再往里才是规则和账号的限制：

```
最终权限 = min(scope 上限, 密钥权限, 账号的限制, 这把 key 的规则)
```

所以一把 key 可能**看着有写、其实写不了**：scope 里有 `write`、但密钥权限是
「可读」。这种情况卡片上会写明「写（已被密钥权限挡住）」，不会让人以为它
还能写。

---

## 2.5 一把 key 能看到哪里

scope 说的是"能做什么"，不是"能碰到什么"。一把 key 还可以有一份自己的**可见范围**：
一把 key 有两样总开关和三张目录清单。

- **密钥权限**：`可读` 或 `可读写`。这是这把 key 的上限，选了「可读」它就永远改不了东西。
- **默认可见范围**：`整个网盘` 或 `只有下面列出的`。这是没被清单提到的地方怎么办。

清单挂在 key 上，不挂在文件夹上——key 的数量少而稳，文件夹的数量一直在长，
新增一个私密目录的代价是"每把 key 各写一条"，而不是"每个目录写一条"。

### 三张清单

| 清单 | 意思 |
|---|---|
| **可见目录** | 看得见，也改得动 |
| **只读目录** | 看得见，但不能改 |
| **不可见目录** | 连目录都列不出来，直接访问返回 403 |

路径在哪张清单里，就是它在那张清单的权限里——不用再单独挑一个模式。

### 规则怎么合并

几样东西取**最严**的一个：

```
最终权限 = min(scope 上限, 密钥权限, 账号的限制, 这把 key 的规则)
```

- **scope 是上限**：一把 `read` 的 key 拿不到写权限，规则也救不回来
- **密钥权限是上限**：选了「可读」，清单里写「可见目录」也没用，它改不了任何东西
- **账号的限制是底线**：key 拿到的不会比它的账号更多
- **规则**：最深的那条说了算；同一个路径上多条，取最严

还有一条：**登录的管理员什么都能看，key 不能**。key 是对账号的一次委托，
委托可以比主人窄——你本人什么都能看，但你发出去的那把 key 只能看一半，
这正是把网盘交给 agent 时要的效果。

同样地，**key 也拿不到管理员身份**：它能做的上限是 scope，管理员的那套
"什么都能看、什么都能改"只留给坐在键盘前的人。

### 规则长什么样

一条规则说两件事：一个路径，和一把 key 在那里能干什么。

| 模式 | 意思 |
|---|---|
| `none` | 连目录都列不出来，直接访问返回 403 |
| `read` | 能看，不能改 |
| `write` | 和平时一样 |

规则可以只对**一把 key**（`scope: "token"`），也可以对**所有 key**（`scope: "all"`）。
后者是"某个目录谁都不能看"只写一遍的办法；某把 key 可以在同一个路径上用自己的规则盖过它。
在页面上这两者分开：每把 key 旁边是它自己的三张清单，
「所有 key 共同的规则」是单独的一块，给所有 key 一起用。

### 怎么配

在「设置 → 安全 → API Token」里，每把 token 旁边的「可见范围」按钮。

路径不用手写：每一张表旁边有个「挑一个」，打开的就是网盘本身，
一层一层点进去挑，挑中的路径会填进输入框。已经有的一条会标出来，
省得同一个地方写两遍。手打路径也行，但打错了没人会发现——
一条关于不存在的地方的规则，什么也没说，却看起来好好的。
所以页面会标出「已经不在了」的规则：那个地方真的没了。

```bash
# 看一把 key 的规则
GET /api/auth/tokens/{id}/acl

# 加一条规则（mode: none | read | write）
POST /api/auth/tokens/{id}/acl
{"path": "/合同", "mode": "none", "scope": "token"}

# 改密钥权限（read | write）
POST /api/auth/tokens/{id}/acl/permission
{"mode": "read"}

# 改这把 key 有没有写的能力（scopes: read | write）
POST /api/auth/tokens/{id}/scopes
{"scopes": ["read", "write"]}

# 改默认可见范围（all | none）
POST /api/auth/tokens/{id}/acl/default
{"mode": "none"}

# 所有 key 共同的规则
GET  /api/auth/acl/global
POST /api/auth/acl/global
{"path": "/私密", "mode": "none"}

# 删一条规则
DELETE /api/auth/tokens/acl/{rule_id}
```

### 有几件事要知道

- **搜索、目录树、打包下载都照这个范围走**：看不见的东西不会出现在搜索结果里，
  也不会被打包带走（压缩包里只有调用者能看见的部分）。
- **沙箱不开放给 key**：`run_command` 会把整个存储根挂进去，没法按某把 key 的
  范围收窄，所以 key 一律不给它——需要执行命令的 agent 请走普通接口。
- **key 也能调 agent 对话接口**（读、写、搜索那些工具），它们都走同一套范围判断。
- **回收站、上传日志、索引里的文件列表，也照这个范围走**：看不见的文件夹，
  连里面被删掉的文件名、上传记录、向量片段预览都不会出现。回收站里的**还原**和
  **清除**同样照这个范围走：还原要能在原处写（放回去就是写），清除至少要能看见，
  否则知道了条目 id 就能把看不见的文件夹里的东西取回来。
- **key 进不了管理接口**：用户、密钥、设置、索引这些页面只认网页登录。
- **key 不能签发 key，也不能吊销别人的 key**：一把 key 顶多能吊销自己。
  否则它可以给自己发一把更宽的 key，可见范围就只是个设置而不是边界了。
- **key 默认不能永久删除**：`permanent=true` 会跳过回收站、连同版本历史一起清掉，
  正是 agent 最容易做的破坏。没有管理员打开「允许永久删除」的 key 调它会被
  `403` 拒绝，只能先进回收站；回收站里单条彻底销毁同样要先有这个权限。
  清空回收站、清过期项一直是管理员专属。详见 2.7。

---

## 2.6 沙箱：让一把 key 在机器上跑命令

沙箱（bubblewrap）让命令能在这台机器上执行，但看不见机器的其他部分：
没有网络，看不到数据库和设置，只看得到网盘。

**默认每把 key 都没有它。** 要给某把 key，就两个开关：

1. 「设置 → 安全 → API Token」里的**总开关**「允许 key 使用沙箱」；
2. 那把 key 旁边的**「沙箱（关）」**按钮，点成「开」。

两处都打开，这把 key 才能在沙箱里执行命令。审计日志里会留下每一次执行。

沙箱里能看到的网盘，就是这把 key 能看到的那些目录：

| key 的范围 | 沙箱里 |
|---|---|
| 默认全可见 | 整个存储根，可读可写 |
| 某目录 `none` | 该目录是空的（路径还在，里面没有东西） |
| 某目录 `read` | 该目录只读 |
| 默认全不可见 | 根目录是空的，只有规则放行的目录在里面 |

也就是说：**沙箱不是绕过规则的另一条路，而是让规则在里面也成立**。
总开关随时可以关掉，用来一键收回所有 key 的沙箱。

> 外接 agent（Claude Code、Codex 之类）一般用不着沙箱：它们自己有沙箱，
> 而且走的是这里的普通接口，每一条路径都照范围检查。本机的沙箱是给
> 「在服务器上跑的对话」用的权宜之计。

---

## 2.7 永久删除：默认只能进回收站

删除接口的 `permanent=true` 不进回收站，直接删文件并把它的版本历史一起丢掉。
所以**默认每把 key 都不允许永久删除**：

| 操作 | 普通 key | 开了「允许永久删除」的 key | 管理员会话 |
|---|---|---|---|
| `POST /api/fs/delete {"permanent":false}`（进回收站） | ✅ | ✅ | ✅ |
| `POST /api/fs/delete {"permanent":true}`（彻底删除） | ❌ 403 | ✅ | ✅ |
| `DELETE /api/fs/trash/{id}`（销毁回收站里的某一项） | ❌ 403 | ✅ | ✅ |
| `POST /api/fs/trash/empty`、`/purge-expired` | ❌ 403（管理员专属） | ❌ 403 | ✅ |

打开方式（只有管理员能改）：

```bash
# 签发时直接打开（默认不写就是不允许）
curl -s -X POST "$SFM_SERVER/api/auth/tokens" \
  -H "Authorization: Bearer $SESSION" \
  -H 'Content-Type: application/json' \
  -d '{"name":"备份清理脚本","scopes":["write"],"expires_days":90,"allow_permanent_delete":true}'

# 给已有的 key 打开 / 关掉
curl -X POST "$SFM_SERVER/api/auth/tokens/<id>/permanent-delete" \
  -H "Authorization: Bearer $SESSION" \
  -H 'Content-Type: application/json' \
  -d '{"enabled":true}'
```

页面上的做法：设置页「安全」→「API Token」卡片里，每把 key 的「更多操作（⋯）」菜单里有
「允许永久删除 / 禁止永久删除」；打开后列表里会出现红色的「可永久删除」标记。
签发新 token 时也有一组「永久删除：不允许（默认）/ 允许」的选项，只有管理员看得到。

审计日志里对应 `token.permanent_delete_set`。回收站默认**永不自动删除**：
删掉的东西一直留着，要清空得自己去回收站点「清空回收站」；也可以在
设置 → 索引与自动化 → 「回收站保留天数」里填天数（7 / 30 / 90…），之后超期的
条目由后台自动清理。

---

## 2.8 审计日志

做过的事都记下来了：谁删了文件、谁签发了哪把 key、谁改了哪条规则、
谁在沙箱里执行了什么命令。

```bash
# 最近 200 条
GET /api/audit?limit=200

# 按人过滤
GET /api/audit?actor=admin

# 按动作过滤（动作名如 file.deleted、token.created、sandbox.command）
GET /api/audit?action=file.deleted
```

网页上在「设置 → 审计」，可以按人和动作过滤。

只有管理员看得到。记的是网盘路径，不是宿主机路径。

### 删掉旧的

记录是留底的，不能一直攒着。删掉某一天之前的：

```bash
# 把 2026-12-01 之前的记录都删掉
DELETE /api/audit?before=2026-12-01
```

日期写成日历上的样子就行，删的是那天零点之前的。删除这件事本身也会记下来，
所以「谁在什么时候清了记录」也在记录里。

网页上在「设置 → 审计」下方有同样的按钮。

---

## 3. 调用 API

两种请求头都支持，任选一种：

```bash
# Bearer
curl -H "Authorization: Bearer $SFM_TOKEN" "$SFM_SERVER/api/fs/browse?path=/"

# X-API-Key
curl -H "X-API-Key: $SFM_TOKEN" "$SFM_SERVER/api/fs/browse?path=/"
```

token 不要放在 URL 查询参数里，避免进访问日志。

---

## 4. 常用接口

路径参数都是相对存储根目录或存储根下的绝对路径；有空格/中文时记得 URL 编码。

### 文件浏览与读取

```bash
# 列目录
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/browse?path=/docs"

# 目录树
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/tree?path=/&depth=2"

# 文件信息
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/info?path=/docs/report.pdf"

# 文本内容（分页，按字符）
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/content?path=/docs/notes.txt&offset=0&limit=50000"

# 文档预览（PDF/Word/Excel/PPT 由服务端抽取）
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/preview?path=/docs/report.docx"

# 在浏览器里显示（PDF 用它放进 <iframe>；下载那个会存到磁盘，页面是空的）
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/inline?path=/docs/report.pdf"

# 下载
curl -H "Authorization: Bearer $SFM_TOKEN" \
  -o report.pdf \
  "$SFM_SERVER/api/fs/download?path=/docs/report.pdf"

# Range 断点续传
curl -H "Authorization: Bearer $SFM_TOKEN" \
  -H "Range: bytes=0-1048575" \
  -o part0 \
  "$SFM_SERVER/api/fs/download?path=/docs/report.pdf"

# 目录打包
curl -H "Authorization: Bearer $SFM_TOKEN" \
  -o docs.zip \
  "$SFM_SERVER/api/fs/download-zip?path=/docs"
```

### 文件写操作

```bash
# 新建文件夹
curl -X POST "$SFM_SERVER/api/fs/create_folder" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"path":"/docs","name":"archive"}'

# 移动 / 重命名
curl -X POST "$SFM_SERVER/api/fs/move" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"src":"/docs/a.pdf","dest":"/docs/archive/a.pdf"}'

# 复制（overwrite: never / rename / replace）
curl -X POST "$SFM_SERVER/api/fs/copy" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"src":"/docs/a.pdf","dest":"/docs/b.pdf","overwrite":"never"}'

# 删除（默认进回收站；permanent=true 才彻底删除，且要求这把 key 被管理员
# 打开了「允许永久删除」，否则 403 —— 见 2.7）
curl -X POST "$SFM_SERVER/api/fs/delete" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"path":"/docs/b.pdf","permanent":false}'
```

### 改一段文本

文本文件不必整份搬。读取接口现在会返回内容的 hash，写的时候带上它，就能在两个人同时改
同一个文件时挡住后一个：

```bash
# 读一段（返回里有 hash）
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/content?path=/docs/notes.md&offset=0&limit=50000"

# 改一段（offset / length 按字符计）
curl -X PATCH "$SFM_SERVER/api/fs/content?path=/docs/notes.md&offset=0&length=5" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'If-Match: 3f786850e387550fdab836ed7e6dc881de23001b' \
  -d '{"text": "Hello"}'

# 末尾追加
curl -X POST "$SFM_SERVER/api/fs/content/append?path=/docs/notes.md" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"text": "新的一行"}'

# markdown 按章节改：先看有哪几节，再改其中一节
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/fs/units?path=/docs/notes.md"

curl -X PUT "$SFM_SERVER/api/fs/unit?path=/docs/notes.md&id=2" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"text": "新的正文", "if_match": "……"}'
```

写接口受同一套权限管：**只能读的 key 读得了单元，写不了单元**。这一组接口的完整说明见
[api-content.md](api-content.md)。

### 上传

小文件，一个 multipart 请求：

```bash
curl -X POST "$SFM_SERVER/api/fs/upload?path=/docs&overwrite=never" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -F "files=@report.pdf"
```

大文件，分片（4 MiB 一片为例）：

```bash
FILE=report.pdf
SIZE=$(stat -c%s "$FILE")
CHUNK=4194304
TOTAL=$(( (SIZE + CHUNK - 1) / CHUNK ))
FP="${SIZE}:$(stat -c%Y "$FILE")"

INIT=$(curl -s -X POST "$SFM_SERVER/api/fs/upload/init?path=/docs&name=$(basename "$FILE")&size=$SIZE&total_chunks=$TOTAL&fingerprint=$FP" \
  -H "Authorization: Bearer $SFM_TOKEN")
UPLOAD_ID=$(echo "$INIT" | jq -r .upload_id)

split -b "$CHUNK" -d -a 6 "$FILE" /tmp/sfm-chunk.
i=0
for part in /tmp/sfm-chunk.*; do
  curl -s -X POST "$SFM_SERVER/api/fs/upload/chunk?upload_id=$UPLOAD_ID&index=$i" \
    -H "Authorization: Bearer $SFM_TOKEN" \
    -H 'Content-Type: application/octet-stream' \
    --data-binary "@$part"
  i=$((i + 1))
done

curl -s -X POST "$SFM_SERVER/api/fs/upload/complete?upload_id=$UPLOAD_ID&overwrite=never" \
  -H "Authorization: Bearer $SFM_TOKEN"
```

- 分片大小上限默认 16 MiB
- 相同 `name + size + fingerprint + owner` 的未完成上传会续传
- `overwrite` 可选 `never` / `rename` / `replace`

### 搜索

```bash
# 按文件名
curl -H "Authorization: Bearer $SFM_TOKEN" \
  "$SFM_SERVER/api/search/query?query=report&limit=20"

# 关键词 + 语义混合检索
curl -X POST "$SFM_SERVER/api/search/hybrid?query=%E5%90%88%E5%90%8C&mode=hybrid&top_k=10" \
  -H "Authorization: Bearer $SFM_TOKEN"
```

`mode` 可选 `hybrid` / `keyword` / `semantic`。语义检索需要配置 embedding 服务。

### 收藏、回收站、版本

```bash
curl -H "Authorization: Bearer $SFM_TOKEN" "$SFM_SERVER/api/favorites"
curl -H "Authorization: Bearer $SFM_TOKEN" "$SFM_SERVER/api/fs/trash"
curl -H "Authorization: Bearer $SFM_TOKEN" "$SFM_SERVER/api/fs/versions?path=/docs/report.pdf"
```

### 管理接口（需要 `admin` scope）

```bash
# 共享链接
curl -X POST "$SFM_SERVER/api/shares" \
  -H "Authorization: Bearer $SFM_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"path":"/docs/report.pdf","expiry_days":7,"password":"","max_downloads":0}'

# 用户
curl -H "Authorization: Bearer $SFM_TOKEN" "$SFM_SERVER/api/users"

# 设置
curl -H "Authorization: Bearer $SFM_TOKEN" "$SFM_SERVER/api/settings"
```

---

## 5. 管理 token

```bash
# 列出自己的 token（不返回明文）
curl -H "Authorization: Bearer $SESSION" "$SFM_SERVER/api/auth/tokens"

# 改名。名字只是给人看的标签，改它不影响这把 key 的任何权限，
# 但它是列表里唯一能区分两把 key 的东西 —— 吊销前值得先确认自己看的是哪一把。
curl -X PATCH "$SFM_SERVER/api/auth/tokens/<id>" \
  -H "Authorization: Bearer $SESSION" \
  -H 'Content-Type: application/json' \
  -d '{"name":"备份任务"}'

# 改这把 key 有没有写的能力。scope 是每次请求现从库里读的，所以改完
# 立刻生效，密钥本身不用换——这把 key 原来只读，现在能写了。
# （和「密钥权限」是两回事：那把 key 最多能做到哪。这个是它有没有写的能力。）
curl -X POST "$SFM_SERVER/api/auth/tokens/<id>/scopes"   -H "Authorization: Bearer $SESSION"   -H 'Content-Type: application/json'   -d '{"scopes":["read","write"]}'

# 换一把新密钥。名字、权限、可见目录、有效期全都保留，只换密钥本身，
# 旧的立刻失效。副本弄丢了用这个，不用重新配一遍规则。
# 可选 body：{"revealable": true} 让新密钥「多次可见」，false 改回「单次可见」。
curl -X POST "$SFM_SERVER/api/auth/tokens/<id>/rotate" \
  -H "Authorization: Bearer $SESSION"

# 再看一眼「多次可见」密钥的明文（「单次可见」的 key 会得到 409）。
curl -H "Authorization: Bearer $SESSION" "$SFM_SERVER/api/auth/tokens/<id>/secret"

# 把一把「多次可见」的 key 改回「单次可见」：丢掉留存的明文，
# 密钥本身不变（还在用它的人不受影响），只是以后不能再查看。
curl -X POST "$SFM_SERVER/api/auth/tokens/<id>/hide" \
  -H "Authorization: Bearer $SESSION"

# 允许 / 禁止这把 key 永久删除（只有管理员能改；默认不允许）
curl -X POST "$SFM_SERVER/api/auth/tokens/<id>/permanent-delete" \
  -H "Authorization: Bearer $SESSION" \
  -H 'Content-Type: application/json' \
  -d '{"enabled":true}'

# 吊销
curl -X DELETE "$SFM_SERVER/api/auth/tokens/<id>" \
  -H "Authorization: Bearer $SESSION"
```

名字留空会按**签发时刻**命名（`apikey-20261225-1154`），最长 100 个字。
不给名字的 key 不会撞名 —— 列表里就是靠名字分清哪一把的。

## 密钥明文可见性：单次可见 / 多次可见

密钥的**校验始终走 SHA-256 哈希**，两种模式没有区别。区别只在**明文本身**：

| 模式 | 服务器存什么 | 之后还能看吗 |
|---|---|---|
| `单次可见`（默认） | 只存哈希 | 不能。明文只在签发（或换密钥）的响应里出现一次 |
| `多次可见` | 哈希 + 明文 | 能。列表里随时可以「查看密钥」 |

签发时用 `revealable` 选择：

```bash
# 多次可见：明文存在服务器上，以后随时能再看
curl -s -X POST "$SFM_SERVER/api/auth/tokens" \
  -H "Authorization: Bearer $SESSION" \
  -H 'Content-Type: application/json' \
  -d '{"name":"饮食健康管理","scopes":["read"],"expires_days":90,"revealable":true}'
```

代价要说清楚：**「多次可见」意味着明文写在管理目录的数据库里**，跟着冷备份一起走。
如果那台机器的库文件被人读到，这些 key 就等于被读到；「单次可见」的不会。
所以默认是单次可见，什么时候需要反复查看再开。

「单次可见」不等于「弄丢了就没了」：对这把 key 执行 `rotate` 就能拿到一把新的，
名字和规则都还在。想换密钥的原因通常也正是这个 —— 怀疑旧的那把泄露了，
换一把旧的立刻作废。想从「单次可见」改成「多次可见」，同样要 `rotate`
（旧的明文是哈希，变不回字符串；换一把才会留下新的明文）。

注意：用 API token 调 `PATCH /api/auth/tokens/<id>`、`POST /api/auth/tokens/<id>/rotate`
和 `DELETE /api/auth/tokens/<id>` 都可以，但只能改/换/吊销自己的 token；
`read` token 不能动别的 token 或提升权限。

页面上的做法：设置页「安全」→「API Token」卡片里，点一下名字就能改（回车保存，Esc 取消），
点「换一把」就换一把新密钥（旧的立刻失效，名字和规则不变），点「吊销」就吊销。

---

## 6. 错误格式

失败时统一返回：

```json
{"detail": "人话说明"}
```

常见状态码：

| 状态码 | 含义 |
|---|---|
| 401 | 没有 token、token 无效或过期 |
| 403 | token scope 不够，或目录权限不允许 |
| 404 | 文件/目录不存在 |
| 409 | 同名冲突、目录非空等 |
| 413 | 分片/请求体过大 |
| 503 | 服务忙、外部模型未配置等 |

---

## 7. 安全建议

- token 等价于密码，不要提交到 Git、不要写进 URL
- 长期集成用 API token，不要存账号密码
- 按最小权限发：只读脚本给 `read`，备份/上传脚本给 `write`
- 定期轮换，离职/脚本下线时立即吊销
- 通过公网访问时务必套 HTTPS 或 Cloudflare Tunnel / VPN；当前服务本身是 HTTP
- 默认「单次可见」：数据库只存 token 的 SHA-256，明文只在创建时返回一次；
  「多次可见」的 key 会把明文一起存下来（见第 5 节）
