# 上游源码地图

**出问题时读哪里。**

仓库：<https://github.com/wrong-nebula/sculta>
（正在改名 Forma —— release 产物已经叫 `forma-*`，仓库名还是 `sculta`）

本 skill 的文档是**快照**，源码才是 ground truth。这张表告诉你该读哪个文件。

---

## crate 结构

| crate | 行数 | 管什么 |
|---|---|---|
| `sculta-core` | 31.9k | 几何内核：多边形网格、布尔、倒角、抽壳、细分、放样、扫掠、螺纹、齿轮、空间查询、渲染、导出 |
| `sculta-lang` | 3.9k | Sculta-Pipe 语言的解析与求值 |
| `sculta-cli` | 675 | `sculta` 命令行 |
| `sculta-mcp` | 1.7k | MCP 服务器（4 个工具） |
| `sculta-print` | 13.9k | 打印后端：DFM 审计、摆放求解、3MF 导出 |
| `sculta-cad` | 5.2k | ISO 配合表、CNC DFM、STEP/NURBS |
| `sculta-server` | 814 | 无依赖 HTTP 微服务 |
| `sculta-wasm` | 878 | WASM 打包 |

`sculta-core` 里 27 个文件，主要的：

```
mesh.rs  primitives.rs  ops.rs  selector.rs  invariants.rs
features.rs  spatial.rs  export.rs  import.rs  units.rs
boolean.rs  analytic.rs  curves.rs  deform.rs  remesh.rs  uv.rs
step_brep.rs  scene.rs  instancing.rs  render/  math.rs
```

---

## 我要查 X，去读哪个文件

| 问题 | 去看 |
|---|---|
| 某种建模操作支不支持、参数叫什么 | `crates/sculta-lang/src/pipeline.rs` |
| 基本体和操作的完整列表 | `crates/sculta-core/src/primitives.rs`、`ops.rs` |
| 语义选择器（`vertical`/`top_rim`/…）的合法取值 | `crates/sculta-core/src/selector.rs` |
| 严格模式到底检查什么、水密怎么判定 | `crates/sculta-core/src/invariants.rs` |
| 壁厚怎么测的、为什么报这个数 | `crates/sculta-print/src/dfm.rs`（`evaluate_part_*` 系列） |
| 9 项检查的判定名和顺序 | `crates/sculta-print/src/dfm.rs` 约 280 行 |
| 打印机 / 材料档位的原始数值 | `crates/sculta-print/src/profiles.rs` |
| 换料废料怎么算的 | `crates/sculta-print/src/profiles.rs`（`PurgeModel` 系列） |
| 摆放求解的代价函数 | `crates/sculta-print/src/orient.rs` |
| 3MF 到底写了哪些文件 | `crates/sculta-print/src/export_3mf.rs` |
| core 的 3MF 为什么是空的 | `crates/sculta-core/src/export.rs` |
| 单位换算 | `crates/sculta-core/src/units.rs` |
| ISO 273 / DIN 974 配合表 | `crates/sculta-cad/src/fits.rs` |
| CLI 参数和退出码 | `docs/reference/cli.md` |
| 格式矩阵（什么能进能出） | `docs/reference/language-and-formats.md` |
| MCP 工具 schema | `docs/reference/apis.md` |
| 语言权威速查（最省事） | `sculta spec` 或 `grammar/sculta_pipe.gbnf` |

### 一条已经验证过的对照

`crates/sculta-core/src/export.rs` 里搜 `Metadata` / `model_settings` /
`project_settings` / `plate_1` / `basematerials` / `colorgroup` —— **零命中**。

`crates/sculta-print/src/export_3mf.rs` 里同样的关键词 —— 写全了 4 个
`Metadata/*.config` 加缩略图。

这就是"core 的 3mf 是空壳、`sculta-print export` 才是完整交付"的源码依据。

---

## 设计文档（RFC）

`contribute/` 里是**还没实现的蓝图**，写着作者打算往哪走：

| 文件 | 内容 | 状态 |
|---|---|---|
| `sculta-print.md` | 3D 打印 DFM 与多色 3mf 的完整蓝图 | Tier 1 已实现，Tier 2/3 待做 |
| `craftsmanship.md` | 工艺 lint 的设计 | 部分实现 |
| `retopo.md` | 重拓扑 | 规划中 |
| `sculta-ue.md` | UE5 / OpenUSD | 规划中 |

**看这些能知道方向，但别把没实现的东西当成有的。**
（比如蓝图里 Tier 1 标 "Shipped"，可 `gate.rs` 自己写着 *not in the crate yet*。）

---

## 拿到源码

```bash
git clone https://github.com/wrong-nebula/sculta.git
cd sculta

cargo build --release                  # 只编默认成员（core/lang/cli/mcp）
cargo build --release -p sculta-print  # 打印后端，要单独编（不在 default-members）
```

---

## 交叉验证的顺序

**先问工具，再读源码。** 顺序错了会浪费时间。

| 顺序 | 手段 | 问什么 |
|---|---|---|
| 1 | `sculta --version` | 我跑的是哪一版？文档对得上吗？ |
| 2 | `sculta spec` / `sculta spec --topic X` | 这门语言现在支持到哪？（比任何文档都准） |
| 3 | `sculta --help` | CLI 实际有哪些子命令和参数？ |
| 4 | `sculta eval --json` | 实际返回哪些字段？ |
| 5 | 读源码 | 前四个对不上、或者要更细的语义时 |

已知的文档与现实不符的例子：

- README 写 `sculta inspect <file.stl>` —— **0.4.6 里没有这个子命令**，那是 MCP 的 `inspect` 工具
- README 写 `sculta draw` 出 "dimensioned 1200×900 blueprint" —— 实际 CLI 帮助写的是 "3-view orthographic blueprint SVG"

所以：**别照 README 硬套，先问工具。**
