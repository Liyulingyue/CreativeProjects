import { useEffect, useState } from "react";
import { getWebInfo } from "@/api/web";
import { getWebServerInfo, setWebMode } from "@/api/desktop";
import { isWebMode } from "@/api/client";
import type { WebInfo } from "@/api/web";

/**
 * Web 模式面板。
 *
 * 桌面形态：这里能开/关 Web 模式，并显示局域网访问地址和令牌。
 * 网页形态（浏览器打开的）：只提示当前形态 —— 访问地址和令牌只有本机看得到。
 */
export function WebModePanel() {
  const web = isWebMode();
  const [info, setInfo] = useState<WebInfo | null>(null);
  const [server, setServer] = useState<WebInfo | null>(null);
  const [port, setPort] = useState(8001);
  const [lan, setLan] = useState(true);
  const [busy, setBusy] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const done = () => active && setLoaded(true);
    if (web) {
      // 网页形态：只需要知道「我能不能拿到信息」
      getWebInfo().then((result) => {
        if (!active) return;
        setInfo(result);
        done();
      });
    } else {
      getWebServerInfo().then((result) => {
        if (!active) return;
        setServer(result);
        if (result) setPort(result.port);
        done();
      });
    }
    return () => {
      active = false;
    };
  }, [web]);

  const copy = async (label: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(label);
      window.setTimeout(() => setCopied(null), 1500);
    } catch {
      // 剪贴板不可用（非 https / 无权限）——用户可以手动选中复制
    }
  };

  const toggle = async () => {
    setBusy(true);
    setError(null);
    try {
      const next = server ? null : await setWebMode(true, port, lan);
      if (!next && server) {
        await setWebMode(false, 0, false);
      }
      setServer(next);
    } catch (e) {
      setError(e instanceof Error ? e.message : "操作失败");
    } finally {
      setBusy(false);
    }
  };

  if (!loaded) return null;

  // ---------------------------------------------------------------- 网页形态
  if (web) {
    return (
      <div className="web-mode">
        <p className="web-mode__hint">
          当前是<b>网页模式</b>（通过浏览器访问）。页面与后端同源，请求直接发到当前地址，
          不需要额外配置。
        </p>
        {info && (
          <p className="web-mode__hint">
            后端监听在 <code>{info.localUrl}</code>
            {info.requiresToken && "（局域网访问需要令牌）"}
          </p>
        )}
      </div>
    );
  }

  // ---------------------------------------------------------------- 桌面形态
  return (
    <div className="web-mode">
      <p className="web-mode__hint">
        开启后这台机器会起一个网页服务，手机、平板、别的电脑用浏览器打开下面的地址就能用
        PhotoAnalyzer —— 不需要装客户端。
      </p>

      {!server ? (
        <>
          <div className="web-mode__row">
            <label className="web-mode__label">
              端口
              <input
                className="web-mode__port"
                type="number"
                min={0}
                max={65535}
                value={port}
                onChange={(e) => setPort(Number(e.target.value))}
              />
            </label>
            <label className="web-mode__label">
              <input
                type="checkbox"
                checked={lan}
                onChange={(e) => setLan(e.target.checked)}
              />
              允许局域网访问
            </label>
            <button className="btn btn--primary btn--sm" onClick={toggle} disabled={busy}>
              {busy ? "开启中…" : "开启 Web 模式"}
            </button>
          </div>
          <p className="form-hint">
            端口填 0 就是随机端口。允许局域网访问后，同网段的设备需要带访问令牌才能调接口
            —— 令牌只有本机能看到。
          </p>
        </>
      ) : (
        <>
          <div className="web-mode__row">
            <span className="web-mode__label">状态</span>
            <span className="web-mode__badge">已开启 · 端口 {server.port}</span>
            <button className="btn btn--sm" onClick={toggle} disabled={busy}>
              {busy ? "关闭中…" : "关闭"}
            </button>
          </div>

          {server.lanUrls.length === 0 ? (
            <p className="web-mode__hint">
              没有检测到局域网地址（这台机器可能没接局域网）。
            </p>
          ) : (
            server.lanUrls.map((url) => (
              <div key={url} className="web-mode__row">
                <code className="web-mode__url">{url}</code>
                <button className="btn btn--sm" onClick={() => copy(url, url)}>
                  {copied === url ? "已复制 ✓" : "复制"}
                </button>
              </div>
            ))
          )}

          <div className="web-mode__row">
            <code className="web-mode__url">{server.localUrl}</code>
            <button className="btn btn--sm" onClick={() => copy(server.localUrl, server.localUrl)}>
              {copied === server.localUrl ? "已复制 ✓" : "复制"}
            </button>
          </div>

          {server.token && (
            <div className="web-mode__row">
              <span className="web-mode__label">访问令牌</span>
              <code className="web-mode__url">{server.token}</code>
              <button className="btn btn--sm" onClick={() => copy(server.token!, server.token!)}>
                {copied === server.token ? "已复制 ✓" : "复制"}
              </button>
            </div>
          )}

          <p className="form-hint">
            地址里的 <code>#token=…</code> 片段浏览器不会发给服务器，只在用户亲手点开的链接里。
            别把它转发给别人 —— 拿到链接的人就能删你的照片。
          </p>
        </>
      )}

      {error && <p className="error-msg">{error}</p>}
    </div>
  );
}
