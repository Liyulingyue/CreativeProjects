import { useEffect, useMemo, useState } from 'react';
import { createApiToken, fetchCurrentUser, testRemoteAccess } from '../api';
import { copyToClipboard } from '../clipboard';
import { defaultTokenName } from '../tokenNames';
import { useToast } from './ui/Toast';
import { Icon } from './ui/Icon';
import { Card, inputClass } from './settings/shared';

/**
 * How much the key may do. The same choice drives two things: the scope
 * the server puts on a freshly signed key, and the list of operations the
 * generated instructions offer. A key that can only read should not be
 * told to try uploading -- the other agent would meet a 403 and wonder
 * what it did wrong.
 */
type Scope = 'read' | 'write' | 'admin';

const SCOPES: { id: Scope; label: string; hint: string }[] = [
  { id: 'read', label: '只读', hint: '浏览、读取、搜索、下载' },
  { id: 'write', label: '读写', hint: '再加上上传、改名、删除' },
  { id: 'admin', label: '管理员', hint: '再加上用户、共享链接、设置' },
];

const EXPIRY_OPTIONS = [
  { days: 30, label: '30 天' },
  { days: 90, label: '90 天' },
  { days: 365, label: '一年' },
  { days: 0, label: '不过期' },
];

const READ_OPS: [string, string][] = [
  ['列目录', 'GET /api/fs/browse?path=/文档'],
  ['看目录结构', 'GET /api/fs/tree?path=/&depth=2'],
  ['查文件信息', 'GET /api/fs/info?path=/报告.pdf'],
  ['读文本内容', 'GET /api/fs/content?path=/笔记.md&offset=0&limit=50000'],
  ['看一个文件有几块（markdown 按章节，其它文本按行）', 'GET /api/fs/units?path=/笔记.md'],
  ['读其中一块', 'GET /api/fs/unit?path=/笔记.md&id=2'],
  ['预览文档（PDF/Word/Excel/PPT 抽正文）', 'GET /api/fs/preview?path=/报告.docx'],
  ['在浏览器里显示一个文件（PDF 用它放进 iframe）', 'GET /api/fs/inline?path=/报告.pdf'],
  ['下载文件', 'GET /api/fs/download?path=/报告.pdf'],
  ['打包下载整个目录', 'GET /api/fs/download-zip?path=/文档'],
  // The two ways back from a mistake.  Without them an agent that
  // writes the wrong thing has no way out except asking the user.
  ['看一个文件的历史版本', 'GET /api/fs/versions?path=/笔记.md'],
  ['看回收站', 'GET /api/fs/trash'],
  ['按文件名找', 'GET /api/search/query?q=关键词'],
  // The hybrid endpoint takes its parameters in the query string, not in a
  // body -- a body is read as nothing at all and the search comes back
  // empty, which looks like "nothing matched". And keyword is the mode
  // that works on a server with no embedding service configured.
  ['按内容全文搜（需先建索引）', 'POST /api/search/hybrid?q=关键词&mode=keyword&top_k=12'],
];

const WRITE_OPS: [string, string][] = [
  ['上传文件', 'POST /api/fs/upload?path=/ （multipart，字段名 files）'],
  ['新建文件夹', 'POST /api/fs/create_folder {"path":"/","name":"新目录"}'],
  ['移动或重命名', 'POST /api/fs/move {"src":"/a.pdf","dest":"/b/a.pdf"}'],
  ['复制', 'POST /api/fs/copy {"src":"/a.pdf","dest":"/b/a.pdf","overwrite":"never"}'],
  ['删除（默认进回收站）', 'POST /api/fs/delete {"path":"/a.pdf","permanent":false}'],
  ['整份改写一个文本文件', 'PUT /api/fs/content?path=/笔记.md {"text":"…"}'],
  ['改一段文本（offset/length 按字符计）', 'PATCH /api/fs/content?path=/笔记.md&offset=0&length=5 {"text":"…"}'],
  ['在文件末尾追加', 'POST /api/fs/content/append?path=/笔记.md {"text":"…"}'],
  ['改其中一块（markdown 的一节）', 'PUT /api/fs/unit?path=/笔记.md&id=2 {"text":"…"}'],
  ['在某一块末尾追加', 'POST /api/fs/unit?path=/笔记.md&id=2 {"text":"…"}'],
  // Rolling back.  The path is a query parameter, not part of the body.
  ['还原某个历史版本', 'POST /api/fs/versions/{id}/restore?path=/笔记.md'],
];

const ADMIN_OPS: [string, string][] = [
  ['管理用户', 'GET/POST/DELETE /api/users'],
  ['共享链接', 'GET/POST/PATCH/DELETE /api/shares'],
  ['改服务设置', 'GET/POST /api/settings'],
  ['AI 服务配置', 'GET/POST /api/providers'],
];

const ADDRESS_KEY = 'sfm.quickConnect.address';

/**
 * What stands in for the key when there is not one yet.
 *
 * The instructions are worth reading before there is a key: a caller
 * that has to sign in first to find out what the server can do is a
 * caller that gives up. So the key is a placeholder and everything
 * else is real.
 */
const KEY_PLACEHOLDER = '<你的密钥>';

function normalizeAddress(raw: string): string {
  return raw.trim().replace(/\/+$/, '');
}

function loadAddress(): string {
  try {
    const saved = localStorage.getItem(ADDRESS_KEY);
    if (saved) return saved;
  } catch {
    // Private mode: the address simply is not remembered.
  }
  return window.location.origin;
}

/**
 * Whether the address on the screen is one the outside world can reach.
 * A LAN address pasted into an agent running on the other side of the
 * country will never answer, and the failure looks like a broken server
 * rather than a wrong address, so the page says which case it is.
 */
function addressHint(address: string): string {
  let host: string;
  try {
    host = new URL(address).hostname;
  } catch {
    return '这个地址不是合法的 URL。';
  }
  const isLocal =
    host === 'localhost' ||
    host === '127.0.0.1' ||
    /^192\.168\./.test(host) ||
    /^10\./.test(host) ||
    /^172\.(1[6-9]|2\d|3[01])\./.test(host);
  if (isLocal) {
    return '这是局域网地址，只有在这个网络里的 Agent 连得上。要接在云端或外面的 Agent，请把地址换成公网的那个（FRP 或反向代理转发过来的）。';
  }
  return '这个地址对外可达，局域网里和外面的 Agent 都能用。';
}

/**
 * The text that goes to the other agent. It has to stand on its own:
 * that agent cannot read the docs on this machine, so the address, the
 * key and the operations it may perform all have to be in here.
 */
function buildBlock(address: string, token: string, scope: Scope): string {
  const ops =
    scope === 'read'
      ? READ_OPS
      : scope === 'write'
        ? [...READ_OPS, ...WRITE_OPS]
        : [...READ_OPS, ...WRITE_OPS, ...ADMIN_OPS];
  const table = ops.map(([what, how]) => `| ${what} | ${how} |`).join('\n');

  const scopeLine =
    scope === 'read'
      ? '只读。可以浏览、读取、预览、下载、搜索；不能上传、改名、删除。'
      : scope === 'write'
        ? '读写。在只读之上增加上传、新建文件夹、移动、复制、删除、改文本。'
        : '管理员。在读写之上还能管用户、共享链接、服务设置和 AI 服务。';

  const writeExample =
    scope === 'read'
      ? ''
      : `
上传一个文件：

    curl -X POST "${address}/api/fs/upload?path=/收件箱" \\
      -H "Authorization: Bearer ${token}" \\
      -F "files=@报告.pdf"

新建一个文件夹：

    curl -X POST "${address}/api/fs/create_folder" \\
      -H "Authorization: Bearer ${token}" \\
      -H 'Content-Type: application/json' \\
      -d '{"path":"/","name":"新目录"}'

改一个 markdown 文件里的某一节（先看有几节，再改其中一节）：

    curl -H "Authorization: Bearer ${token}" "${address}/api/fs/units?path=/笔记.md"

    curl -X PUT "${address}/api/fs/unit?path=/笔记.md&id=2" \\
      -H "Authorization: Bearer ${token}" \\
      -H 'Content-Type: application/json' \\
      -d '{"text":"新的正文"}'

  改一节有两条硬规矩，弄错哪条都很难看出来：

  1. **if_match 用这一节自己的 hash，不是整个文件的 hash**。上面 units 的返回里，
     顶层有一个 hash（整个文件的），每块还有一个自己的 hash。改哪一节就用哪一块的。
     用错文件级的 hash，服务器会一直回 409，而报错说"有人改过了" —— 其实是拿错了。
  2. **text 只是那一节的正文，不含标题行**。写成 "## 二节\\n新正文" 会让标题出现两次。

  改文本的时候带上读到的 hash，这样别人在你之前改过同一个文件时会被拒绝，
  而不是把人家的修改盖掉：

    -d '{"text":"新的正文","if_match":"上一步读到的 hash"}'

  不带 hash 也可以写，只是那样就变成了"谁最后写谁赢"。

改错了能退回去。每次覆盖写入都会留一个版本快照：

    curl -H "Authorization: Bearer ${token}" "${address}/api/fs/versions?path=/笔记.md"
    curl -X POST "${address}/api/fs/versions/{id}/restore?path=/笔记.md"

同名文件怎么处理，copy 的 overwrite 有三种取值：never（默认，目标存在就失败）、
replace（覆盖目标）、rename（目标改名，不覆盖）。move 没有 overwrite 参数，
目标已经存在一律失败。
`;

  const adminNote =
    scope === 'admin'
      ? `
这个密钥是管理员级别的。它可以改服务设置、管用户、吊销共享链接 —— 相当于把整套网盘
的控制权交出去。只读或读写就够了的话，不要用管理员权限。`
      : '';

  return `# 接入 SimpleFileManager

这是一个用 HTTP 访问的网盘，像网络文件夹一样用：路径是目录树，所有操作都是 HTTP 接口，
不需要 SDK，也不需要装任何东西。下面直接给出地址和密钥，可以马上开始调用。

## 地址与密钥

- 地址：${address}
- 密钥：${token}

## 鉴权

每次请求带上一个请求头，二选一：

    Authorization: Bearer ${token}
    X-API-Key: ${token}

不要把密钥放进 URL 的查询参数里，它会落进访问日志。

## 能做什么

路径都相对存储根目录 "/"。中文和空格要 URL 编码（encodeURIComponent）。

| 做什么 | 请求 |
| --- | --- |
${table}

## 示例

列目录：

    curl -H "Authorization: Bearer ${token}" "${address}/api/fs/browse?path=/"

读一个文本文件：

    curl -H "X-API-Key: ${token}" "${address}/api/fs/content?path=/笔记.md"

按文件名搜索：

    curl -H "Authorization: Bearer ${token}" "${address}/api/search/query?q=报告"

按内容全文搜索（找文件里的一句话，而不是文件名）：

    curl -X POST -H "Authorization: Bearer ${token}" \\
      "${address}/api/search/hybrid?q=关键词&mode=keyword&top_k=12"

  注意两点：参数放在 URL 上，不放在 body 里（放 body 会被忽略，搜出来永远是空的）；
  这个搜索走的是服务器的内容索引，**服务器没建过索引就搜不到东西**。
${writeExample}
## 改文本的规矩

- **偏移量按字符数，不是字节**。一个汉字算一个字。
- **只能改文本文件**。图片、PDF、Word 那些只能整份取整份存。
- **写入的文件必须是 UTF-8**，不是的话服务器会拒绝（400）。
- **改之前先读**，把读到的 hash 带上。有人在你之前改过同一个文件时，
  服务器会返回 409 并且不写任何东西 —— 这时候重新读一遍再来。
- **改一节（/api/fs/unit）时，hash 用那一块自己的**，不是整个文件的；
  **text 不含标题行**，带了标题会写成两个标题。
- **改错了可以退**：/api/fs/versions 看历史版本，
  POST /api/fs/versions/{id}/restore?path=… 还原。

## 这个密钥的权限

${scopeLine}

超出权限的请求会被拒绝（403）。遇到 403 说明这件事这个密钥做不了，不要反复重试，
把它告诉用户就好。

## 更省事的一条路：装成 skill

上面这段就是完整的接入说明，照着做即可。如果对方的 Agent 能自己往工作区里写文件，
跟它说一句话更省事，它会自己去取清单和安装指引：

    安装 ${address}/api/connect/skill，密钥 ${token}

它拿到 ${address}/api/connect/skill/list 就知道有哪些文件、怎么装，
再按清单从 ${address}/api/connect/skill/file/<path> 把文件取下来，
写一份 config.json（里面是上面那个地址和密钥）。两条路说的是同一件事。
${adminNote}`;
}

/**
 * The one sentence a person says to their agent.
 *
 * The pasted block above is for an agent that can only be told things
 * in prose. This one is for an agent that can fetch things: the URL
 * points at the skill package, and the agent that fetches it gets
 * both the file list and the instructions for installing it, so it
 * needs nothing else from the person.
 *
 * The address and the key are here because the package deliberately
 * does not carry them -- the package is a template, and the two
 * things that belong to this particular instance and this particular
 * user are written by the agent into its own config.json.
 */
function buildInstallLine(address: string, token: string): string {
  return `安装 ${address}/api/connect/skill，密钥 ${token}`;
}

interface Secret {
  value: string;
  /** A key the server just handed out is only ever shown here, once. */
  origin: 'issued' | 'pasted';
  name?: string;
  expiresDays?: number;
}
export function QuickConnectPage() {
  const { toast } = useToast();
  const [address, setAddress] = useState(loadAddress);
  const [secret, setSecret] = useState<Secret | null>(null);
  const [scope, setScope] = useState<Scope>('write');
  // The name carries the moment it was made, so that two keys signed
  // an hour apart do not end up wearing the same label.
  const [name, setName] = useState(() => defaultTokenName());
  const [expiresDays, setExpiresDays] = useState(90);
  // Whether the plaintext is kept so the key can be viewed again later.
  // Off by default: a key that only has a hash cannot be leaked from a
  // copy of the database.
  const [revealable, setRevealable] = useState(false);
  const [busy, setBusy] = useState(false);
  const [test, setTest] = useState<{ ok: boolean; message: string } | null>(null);
  const [showPaste, setShowPaste] = useState(false);
  // Only an administrator may sign an administrator key, and the server
  // refuses the others. Offering the choice to somebody who cannot have
  // it just produces an error message about the wrong thing.
  const [isAdmin, setIsAdmin] = useState(false);

  useEffect(() => {
    fetchCurrentUser().then(u => setIsAdmin(u.is_admin)).catch(() => setIsAdmin(false));
  }, []);

  // The address is remembered but the key is not: a secret left in the
  // browser's storage is a secret nobody decided to store.
  useEffect(() => {
    try {
      localStorage.setItem(ADDRESS_KEY, address);
    } catch {
      // ignore
    }
  }, [address]);

  const cleanAddress = normalizeAddress(address);
  // The instructions are shown whether there is a key or not: the key
  // is a placeholder and everything else is real. Somebody who has not
  // signed a key yet still needs to know what the server can do.
  const block = useMemo(
    () => (cleanAddress ? buildBlock(cleanAddress, secret?.value ?? KEY_PLACEHOLDER, scope) : ''),
    [cleanAddress, secret, scope],
  );

  // The sentence, for an agent that can fetch the package itself.
  const installLine = useMemo(
    () => (cleanAddress ? buildInstallLine(cleanAddress, secret?.value ?? KEY_PLACEHOLDER) : ''),
    [cleanAddress, secret],
  );

  const handleIssue = async () => {
    setBusy(true);
    setTest(null);
    try {
      const created = await createApiToken({
        name: name.trim() || defaultTokenName(),
        scopes: [scope],
        expires_days: expiresDays,
        revealable,
      });
      setSecret({ value: created.token, origin: 'issued', name: created.name, expiresDays });
      setShowPaste(false);
      toast(
        revealable
          ? '密钥已签发 —— 之后还能在设置页查看'
          : '密钥已签发 —— 明文只显示这一次，复制走',
        'success',
      );
    } catch (e) {
      toast(e instanceof Error ? e.message : '签发失败', 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleTest = async () => {
    if (!secret) {
      toast('先签发或粘贴一个密钥', 'error');
      return;
    }
    setBusy(true);
    setTest(null);
    try {
      setTest(await testRemoteAccess(cleanAddress, secret.value));
    } finally {
      setBusy(false);
    }
  };

  const handleCopyBlock = async () => {
    const ok = await copyToClipboard(block);
    toast(ok ? '接入说明已复制' : '复制失败，请手动选中复制', ok ? 'success' : 'error');
  };

  const handleCopyInstall = async () => {
    const ok = await copyToClipboard(installLine);
    toast(ok ? '安装那句话已复制' : '复制失败，请手动选中复制', ok ? 'success' : 'error');
  };

  const scopeLabel = SCOPES.find(s => s.id === scope)?.label ?? scope;
  const expiryLabel = EXPIRY_OPTIONS.find(e => e.days === expiresDays)?.label ?? '';

  return (
    <div className="flex flex-col h-full bg-slate-50">
      <div className="bg-white border-b border-slate-200 px-4 sm:px-6 py-3 flex items-center justify-between gap-3 flex-shrink-0">
        <div className="flex items-center gap-2">
          <Icon name="zap" size={20} className="text-indigo-600" />
          <span className="text-base font-semibold text-slate-800">快速接入</span>
        </div>
        <button
          onClick={handleTest}
          disabled={busy}
          className="px-4 py-2 rounded-lg text-sm font-medium bg-slate-100 text-slate-600 hover:bg-slate-200 disabled:opacity-40 transition-colors"
        >
          {busy ? '测试中...' : '测试连接'}
        </button>
      </div>

      <div className="flex-1 overflow-y-auto p-4 sm:p-6">
        <div className="space-y-4">
          <Card icon="link" tone="text-indigo-500" title="服务器地址">
            <div className="space-y-2">
              <input
                className={inputClass + ' font-mono text-xs'}
                value={address}
                onChange={e => setAddress(e.target.value)}
                placeholder="http://192.168.0.10:16084"
                spellCheck={false}
              />
              <div className="text-xs text-slate-400 flex items-start gap-1.5">
                <Icon name="info" size={13} className="mt-px flex-shrink-0" />
                <span>{addressHint(cleanAddress)}</span>
              </div>
              {test && (
                <div className={`flex items-center gap-1.5 text-xs ${test.ok ? 'text-green-700' : 'text-red-600'}`}>
                  <Icon name={test.ok ? 'checkCircle' : 'alert'} size={13} />
                  <span>{test.message}</span>
                </div>
              )}
            </div>
          </Card>

          <Card icon="key" tone="text-indigo-500" title="密钥">
            <div className="space-y-3">
              <p className="text-xs text-slate-400">
                密钥代替账号密码，决定这个 Agent 能做什么。下面选的权限同时决定生成的
                接入说明里会列出哪些操作 —— 免得对方试了才发现没有权限。
              </p>

              {secret && (
                <div className={`rounded-lg border p-3 ${secret.origin === 'issued' ? 'border-amber-200 bg-amber-50' : 'border-slate-200 bg-slate-50'}`}>
                  {secret.origin === 'issued' && (
                    <div className="text-xs font-medium text-amber-800 mb-2">
                      这是唯一一次显示完整密钥 —— 之后无法再查看，请现在复制走。
                    </div>
                  )}
                  <div className="flex items-center gap-2">
                    <code className="flex-1 min-w-0 text-xs font-mono bg-white border border-slate-200 rounded px-2 py-1.5 break-all select-all">
                      {secret.value}
                    </code>
                    <button
                      onClick={async () => {
                        const ok = await copyToClipboard(secret.value);
                        toast(ok ? '已复制' : '复制失败，请手动选中复制', ok ? 'success' : 'error');
                      }}
                      className="flex-shrink-0 px-2.5 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 transition-colors"
                    >
                      复制
                    </button>
                    <button
                      onClick={() => setSecret(null)}
                      className="flex-shrink-0 px-2.5 py-1.5 rounded-lg bg-white text-slate-600 text-xs font-medium border border-slate-200 hover:bg-slate-100 transition-colors"
                    >
                      换一个
                    </button>
                  </div>
                  <div className="text-[11px] text-slate-400 mt-1.5">
                    {secret.origin === 'issued'
                      ? `名称「${secret.name}」· 权限 ${scopeLabel} · 有效期 ${expiryLabel}`
                      : '手动粘贴的密钥'}
                  </div>
                </div>
              )}

              <div>
                <div className="text-[11px] font-medium text-slate-500 mb-1.5">权限</div>
                <div className="flex flex-wrap gap-1.5">
                  {SCOPES.filter(s => s.id !== 'admin' || isAdmin).map(s => (
                    <button
                      key={s.id}
                      onClick={() => setScope(s.id)}
                      title={s.hint}
                      className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                        scope === s.id
                          ? 'bg-indigo-600 text-white'
                          : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
                      }`}
                    >
                      {s.label}
                    </button>
                  ))}
                </div>
                <div className="text-[11px] text-slate-400 mt-1">
                  {SCOPES.find(s => s.id === scope)?.hint}
                </div>
              </div>

              <div className="flex flex-wrap gap-3">
                <div className="flex-1 min-w-[160px]">
                  <div className="text-[11px] font-medium text-slate-500 mb-1.5">有效期</div>
                  <div className="flex flex-wrap gap-1.5">
                    {EXPIRY_OPTIONS.map(option => (
                      <button
                        key={option.days}
                        onClick={() => setExpiresDays(option.days)}
                        className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                          expiresDays === option.days
                            ? 'bg-indigo-600 text-white'
                            : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
                        }`}
                      >
                        {option.label}
                      </button>
                    ))}
                  </div>
                </div>
                <div className="flex-1 min-w-[160px]">
                  <div className="text-[11px] font-medium text-slate-500 mb-1.5">名称</div>
                  <input
                    className={inputClass + ' !py-1.5 text-xs'}
                    value={name}
                    onChange={e => setName(e.target.value)}
                    placeholder={defaultTokenName()}
                  />
                  <div className="text-[10px] text-slate-400 mt-0.5">
                    默认按签发时刻命名，一眼能分清是哪一把
                  </div>
                </div>
              </div>

              <label className="flex items-start gap-2 cursor-pointer">
                <input
                  type="checkbox"
                  className="mt-0.5"
                  checked={revealable}
                  onChange={e => setRevealable(e.target.checked)}
                />
                <span className="text-[11px] text-slate-500 leading-relaxed">
                  多次可见（明文留在服务器上，以后还能从设置页再看）
                  <span className="block text-[10px] text-slate-400">
                    默认单次可见：只留哈希。副本丢了点「换一把」就行，规则不用重配。
                  </span>
                </span>
              </label>

              <div className="flex items-center gap-2">
                <button
                  onClick={handleIssue}
                  disabled={busy}
                  className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
                >
                  {busy ? '签发中...' : '签发新密钥'}
                </button>
                <button
                  onClick={() => setShowPaste(v => !v)}
                  className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors"
                >
                  {showPaste ? '收起' : '我已经有密钥了'}
                </button>
              </div>

              {showPaste && (
                <div className="rounded-lg border border-dashed border-slate-300 bg-slate-50/50 p-3">
                  <div className="text-[11px] font-medium text-slate-500 mb-1">
                    粘一个你手上已有的密钥（明文只显示一次的那种）
                  </div>
                  <input
                    className={inputClass + ' font-mono text-xs'}
                    value={secret?.origin === 'pasted' ? secret.value : ''}
                    onChange={e => {
                      const v = e.target.value.trim();
                      setSecret(v ? { value: v, origin: 'pasted' } : null);
                    }}
                    placeholder="sfm_..."
                    spellCheck={false}
                  />
                </div>
              )}
            </div>
          </Card>

          <Card
            icon="bot"
            tone="text-indigo-500"
            title="一句话安装"
            action={
              <button
                onClick={handleCopyInstall}
                disabled={!installLine}
                className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
              >
                复制这句话
              </button>
            }
          >
            {installLine ? (
              <>
                <p className="text-xs text-slate-400 mb-2">
                  {secret
                    ? '把这句话说给要接入的 Agent，它会自己去取 skill 包、装到自己的工作区里。'
                    : '还没有密钥，句子里的密钥是占位符 —— 填了密钥就会换成真的。'}
                </p>
                <div className="text-[11px] leading-relaxed font-mono bg-slate-50 border border-slate-200 rounded-lg p-3 whitespace-pre-wrap break-all text-slate-700">
                  {installLine}
                </div>
                <p className="text-[11px] text-slate-400 mt-2 leading-relaxed">
                  它拿到 <code className="px-1 py-0.5 rounded bg-slate-100 text-slate-500 font-mono">/api/connect/skill/list</code>
                  就知道有哪些文件、怎么装；再按清单把文件取下来，写一份
                  <code className="px-1 py-0.5 rounded bg-slate-100 text-slate-500 font-mono">config.json</code>
                  （地址和密钥）。skill 包里不含地址也不含密钥，所以这两样是现填的。
                </p>
              </>
            ) : (
              <p className="text-xs text-slate-400">先在上面填好地址，这里就会生成一句话。</p>
            )}
          </Card>

          <Card
            icon="sparkles"
            tone="text-indigo-500"
            title="整段说明（复制粘贴）"
            action={
              <button
                onClick={handleCopyBlock}
                disabled={!block}
                className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
              >
                复制整段
              </button>
            }
          >
            {block ? (
              <>
                <p className="text-xs text-slate-400 mb-2">
                  {secret ? (
                    <>
                      整段复制，粘给要接入的 Agent（ZCode、opencode 或别的会调 HTTP 的东西）。
                      它能自己看懂了，不用再去翻接口文档。
                    </>
                  ) : (
                    <>
                      还没有密钥，下面说明里的密钥是占位符
                      <code className="mx-1 px-1 py-0.5 rounded bg-slate-100 text-slate-500 font-mono">
                        {KEY_PLACEHOLDER}
                      </code>
                      —— 其余内容都是真的。填了密钥（或签发一个）就会换成真密钥。
                    </>
                  )}
                </p>
                <pre className="text-[11px] leading-relaxed font-mono bg-slate-50 border border-slate-200 rounded-lg p-3 overflow-x-auto max-h-[420px] overflow-y-auto whitespace-pre-wrap break-all text-slate-700">
                  {block}
                </pre>
              </>
            ) : (
              <p className="text-xs text-slate-400">
                先在上面填好地址，这里就会生成一段可以直接粘给别人的说明。
              </p>
            )}
          </Card>
        </div>
      </div>
    </div>
  );
}
