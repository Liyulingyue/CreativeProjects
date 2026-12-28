import { useState, useEffect } from "react";
import { NavLink, useLocation } from "react-router-dom";

const NAV_ITEMS = [
  { to: "/", icon: "○", label: "概览" },
  { to: "/explorer", icon: "▷", label: "浏览" },
  { to: "/analysis", icon: "◎", label: "分析" },
  { to: "/dedup", icon: "⊡", label: "去重" },
  { to: "/similar", icon: "≋", label: "相似照片" },
  { to: "/cache", icon: "◈", label: "缓存" },
  { to: "/settings", icon: "⚙", label: "设置" },
];

/** 窄屏断点，和 index.css 里的 `@media (max-width: 768px)` 对齐。 */
const NARROW_BREAKPOINT = 768;

export function Sidebar() {
  const [collapsed, setCollapsed] = useState(false);
  // 窄屏（手机）下侧边栏变成抽屉：默认收起，点汉堡按钮滑出来。
  const [narrow, setNarrow] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const location = useLocation();

  useEffect(() => {
    const saved = localStorage.getItem("sidebar-collapsed");
    if (saved) setCollapsed(saved === "true");
  }, []);

  useEffect(() => {
    // 用 innerWidth + resize，不用 matchMedia 的 change 事件 ——
    // 那个事件在部分 WebView 里不触发（改窗口大小后侧边栏不跟着变）。
    const apply = () => setNarrow(window.innerWidth <= NARROW_BREAKPOINT);
    apply();
    window.addEventListener("resize", apply);
    return () => window.removeEventListener("resize", apply);
  }, []);

  // 换页面就把抽屉收起来（不然挡住内容）
  useEffect(() => {
    setDrawerOpen(false);
  }, [location.pathname]);

  const toggle = () => {
    if (narrow) {
      setDrawerOpen((v) => !v);
      return;
    }
    const next = !collapsed;
    setCollapsed(next);
    localStorage.setItem("sidebar-collapsed", String(next));
  };

  const showLabels = narrow ? drawerOpen : !collapsed;
  const className = narrow
    ? `sidebar sidebar--drawer ${drawerOpen ? "sidebar--drawer-open" : ""}`
    : `sidebar ${collapsed ? "sidebar--collapsed" : ""}`;

  return (
    <>
      {narrow && drawerOpen && (
        <div className="sidebar__backdrop" onClick={() => setDrawerOpen(false)} />
      )}
      <aside className={className}>
        <div className="sidebar__header">
          {showLabels && <span className="sidebar__logo">PhotoAnalyzer</span>}
          <button className="sidebar__toggle" onClick={toggle} aria-label="Toggle sidebar">
            {narrow ? (drawerOpen ? "✕" : "☰") : collapsed ? "›" : "‹"}
          </button>
        </div>
        <nav className="sidebar__nav">
          {NAV_ITEMS.map((item) => (
            <NavLink
              key={item.to}
              to={item.to}
              className={({ isActive }) =>
                `sidebar__link ${isActive || (item.to !== "/" && location.pathname.startsWith(item.to)) ? "sidebar__link--active" : ""}`
              }
              title={item.label}
            >
              <span className="sidebar__icon">{item.icon}</span>
              {showLabels && <span className="sidebar__label">{item.label}</span>}
            </NavLink>
          ))}
        </nav>
      </aside>
    </>
  );
}
