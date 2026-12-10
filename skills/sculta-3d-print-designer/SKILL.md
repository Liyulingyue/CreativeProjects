---
name: sculta-3d-print-designer
description: Design 3D-printable parts that actually print. Covers parametric modelling in Sculta-Pipe, watertight/manifold verification, print-readiness auditing (minimum wall, overhang angle, floating islands, bed fit, part clearance, AMS colour swaps) and Bambu/Orca/Prusa-ready .3mf export. Use when the request is "make me something printable", "will this print?", "how should I orient it", "what tolerance do I need", or when modelling a mechanical part for FDM/MSLA/SLS.
---

# Sculta 3D Print Designer

做能印出来的 3D 打印件。

核心区别：不是"生成一个合法的模型"，而是**"生成一个打印机能接受、装得上、强度够的件"**。
所以每个件在交付前要过三道关：**几何合法 → 打印可行 → 交付到位**。

底层是 [Sculta](https://github.com/wrong-nebula/sculta)：1.7MB 的纯 Rust 多边形建模内核，
`npx` 零安装，无需 GPU，无需编译。

```
Sculta-Pipe 脚本
   │
   ├─ 1. 几何关  sculta eval --strict     水密 / 非流形 / 严格模式自动回滚
   ├─ 2. 工艺关  sculta-print check       壁厚 / 悬垂 / 浮岛 / 贴床 / 间隙 / 换料
   └─ 3. 交付关  sculta-print export      带完整切片器元数据的 .3mf
```

## 这个 skill 给你的是什么，不是什么

**任何拿到 Sculta 源码的人都能干这些事。** 这个 skill 不增加任何能力，
它增加的是**指导**：三道关的顺序、每个坑要赔多少时间、工艺判据的数值，
还有"模型合法"和"这玩意儿能印"之间的那条分界线。

**不要把这份文档当成 Sculta 的权威文档。它是二手的。源码才是 ground truth。**

## 上游是活的

Sculta（正在改名 Forma）是个**高频更新**的项目。这份文档是逐条实测 v0.4.6（2026-12）
写出来的。你看到的时候可能已经不是了。

已经发生过的变化：

- release 产物已经改名 `forma-*`（仓库名还是 `sculta`）
- README 说 `sculta inspect <file.stl>` 是 CLI 子命令 —— **0.4.6 里没有**，
  那是 MCP 的 `inspect` 工具
- README 里部分功能和性能描述跟代码对不上

**所以：文档是快照，源码是 ground truth。**

出问题或者文档没覆盖时，按这个顺序查：

1. `sculta --version` —— 我实际跑的是哪一版？文档还对得上吗？
2. `sculta spec` —— 这门语言**现在**支持到哪？（比任何文档都准）
3. **读源码。** `references/upstream.md` 有一张地图，告诉你该读哪个文件能回答哪个问题。

想读源码就 clone 一份：`git clone https://github.com/wrong-nebula/sculta.git`

`run_tests.py` 在实际版本和本 skill 验证过的版本不一致时，会打一条醒目的提醒。

## 30 秒上手

```bash
# 零安装跑一个配方（npx 会缓存 wasm）
npx -y -p sculta-3d sculta eval --strict \
    --out out/part.stl --render out/part.png --scene examples/fan_mount.sculta
```

跑本 skill 的全部检查：

```bash
python3 run_tests.py          # 方法层 + 配方层 + 交付
python3 -m checks.demo out    # 把每个配方的展示件渲染到 out/
python3 -m checks.deliver out # 导出带切片器元数据的 .3mf
```

`python3` 只需要标准库。**不装任何 pip 包。**

## 三道关

### 1. 几何关：严格模式

```bash
npx -y -p sculta-3d sculta eval --strict --json your_part.sculta
```

`--strict` 是默认开的：任何非流形结果都会**自动回滚**并报错。
JSON 里的 `watertight` / `non_manifold_edges` / `non_manifold_verts` / `volume` 是断言依据。

**默认只导出最后赋值的那个部件**。要导出全部命名部件，加 `--scene`。
中间变量用 `_` 前缀，它们不会进入导出。

### 2. 工艺关：打印可行性审计

`sculta-print` 是可选后端，给出 9 项判定：

```bash
sculta-print check part.stl --json --printer bambu_x1c --material PETG
```

| 检查项 | 判什么 |
|---|---|
| `watertight` | 网格是不是合法实体（切片器的前提） |
| `wall_thickness` | 最小壁厚，低于材料下限就是废件 |
| `overhangs` | 悬垂角，超限的面积占比 |
| `bridges` | 无支撑的向下天花板 / 悬臂 |
| `floating_islands` | 浮空岛（脱离床面也脱离下层的碎块） |
| `build_volume` | 装不装得进打印空间 |
| `bed_adhesion` | 贴床面积够不够、会不会翘起来翻倒 |
| `clearance` | 零件之间有没有互相穿插 |
| `material_and_swaps` | 耗材用量、AMS 换料次数与废料 |

**按件审计，不要把多个件塞进一个 STL。** 两个独立实体合成一个网格，
审计器看到的是"非水密"和"浮空岛"的假警报。CLI 没有 `--part`，
用 `pipeline/sculta.py` 的 `run_eval(..., only="件名")`（见下）。

### 3. 交付关：带元数据的 .3mf

```bash
sculta-print export part.stl --out part.3mf --printer bambu_x1c --material PETG
```

写出的 .3mf 包含 `Metadata/model_settings.config`（每件的 extruder 分配）、
`project_settings.config`（耗材颜色/类型/温度、打印空间）、`plate_1.json`（排版）、
`Slic3r_PE_model.config`（PrusaSlicer）、`plate_1.png`（缩略图）。
拖进拓竹 Studio / OrcaSlicer / PrusaSlicer 就能直接开。

注意：`sculta eval --out x.3mf`（core，不带 print 后端）**只写网格**，
没有上面这些元数据。要完整交付就用 `sculta-print export`。

## 配方

`examples/` 里是六个可直接改参数重跑的配方。改顶部的标量就能换尺寸。

| 配方 | 是什么 | 演示的技巧 |
|---|---|---|
| `examples/fan_mount.sculta` | 80/120mm 风扇减震安装板 | 中心过孔、斜切安装长圆孔、外缘倒角 |
| `examples/vent_grille.sculta` | 通风格栅面板 | 阵列开槽、筋宽下限、外形圆角 |
| `examples/enclosure.sculta` | 带公差盖的电子盒（两件） | 抽壳、螺柱布尔、插盖间隙 |
| `examples/cable_clip.sculta` | 线缆沉底卡槽 | 圆柱切槽、避免侧面悬垂、实体重叠 |
| `examples/text_tag.sculta` | 凸字铭牌 | 文字实体、居中对齐、浅浮雕 |
| `examples/insert_boss.sculta` | 热熔螺母柱 | 导入倒角、盲孔深度、柱径下限（规格抄自工艺判据表） |

每个配方头部有 `# expect:` 标注，声明它期望导出哪些部件。

## 接到一个需求怎么做

### 先问清楚三件事

DFM 审计的判据完全取决于**打印机**和**材料** —— 缺了它们，
审计器只能用默认值（`bambu_p1s` + `PLA`）给出一堆无关紧要的结论。

| 要问的 | 为什么 | 不问会怎样 |
|---|---|---|
| 用哪台打印机 | 成形空间、悬垂限位、最小壁厚都按机器走 | 判"装得下"和"悬得住"全在猜 |
| 用什么材料 | 最小壁厚、桥接跨度、收缩率、间隙都按材料走 | 给 ABS 件留 0.2mm 间隙，装不上 |
| 怎么装配 | 配合公差、朝向、公差值 | 装不进去，或者松得晃 |

问不到就明说"按默认的 P1S + PLA 算"，别默默用默认值。

### 再找模板

`examples/` 是一张**技法表**，不是产品目录。挑一个最接近的，
抄它的建模手法，再改参数：

| 你要做的东西 | 从哪个开始抄 |
|---|---|
| 带阵列开槽的面板 | `vent_grille` |
| 带螺丝孔 / 螺柱的壳体 | `enclosure` |
| 卡扣、夹子、配合面 | `cable_clip` |
| 文字、浅浮雕 | `text_tag` |
| **有运动的机构** | 机构比零件难得多，样例帮不上忙 —— 直接看下面那一节 |

### 机构要多一道关：扫一遍行程，或者把平衡条件算出来

零件错了，DFM 审计能抓出来。**机构错了，DFM 审计抓不出来** ——
每个零件都合法，装配间隙也都对，机构照样可能死。
所以做机构要自己加一道检查，**别指望逐件检查能替你发现机构是死的**。

机构分两种，检查方法也不同：

| 机构类型 | 怎么查 | 方法 |
|---|---|---|
| 运动件会把别的件**顶开**（棘爪、卡爪、弹簧臂） | **扫掠**：让运动件走完整程，每一步问"这个件被顶开多少才不打架" | `pipeline/sculta.py` 的 `interference_sweep()` |
| 靠**力矩 / 浮力平衡**推动的连续运动（杠杆、浮子） | **算**：把机构的平衡条件写成公式，量"能不能走到触发点" | 自己写检查脚本，每次重跑 |

扫掠法的现成 API：

```python
from pipeline import sculta

sweep = sculta.interference_sweep(
    moving="_立杆", flexing="_棘爪", script=源码,
    move_axis="z", move_range=(0.0, 30.0, 0.5),
    flex_axis="x", flex_range=(-0.2, 1.6, 0.2),
)
sweep.push_profile()      # 整条行程上"被顶开多少"
sweep.only_pushes_out()   # 只能往外推 = 没被夹死
sweep.teeth()             # 扫出来响几次
```

`interference_sweep` 内部用 `cut` 的体积差算干涉，不用 `intersect`
（不相交时 `intersect` 会报错，把脚本带崩）。

**算式法没有现成 API，因为平衡条件每个机构都不一样** ——
但套路是固定的：把"机构能不能到达触发点"写成一个不等式，
让检查脚本每次重跑。改一个尺寸立刻就能看出机构死没死，
比印出来试快几个数量级。

> 完整实例见本仓库的 `Clepsydra/` 项目（刻漏，两代机构）——
> 那里有整套刻漏的装配检查、机构计算和踩过的坑。
> 它是**项目**，不是 skill 的样例：skill 只收"技法样例"，
> 产品级的多件机构放外面，免得被人当模板抄。

### 然后是三道关

建模 → 严格校验 → DFM 审计 → 交付。顺序别换：
先过 DFM 再改几何，比反过来快得多。

### 交付时别只丢个 STL

把 DFM 报告里的结论一起交出去，用户才有办法打印：

- **文件**：STL（切片用）/ .3mf（直接进拓竹 Studio）
- **材料建议**：按 `references/print-craft.md` 的表选，说明为什么
- **要不要支撑**：DFM 报 `bridges` 就明说需要支撑，支撑哪块
- **公差说明**：配合处留了多少间隙，为什么是这个数
- **装配/使用说明**：先装哪个、往哪装、怎么复位

## 工艺判据

完整表格在 `references/print-craft.md`（我们自己维护的，不依赖任何上游仓库）。
几条最常踩的：

- **壁厚**：FDM 0.84mm 是切片器极限，**功能性零件至少 1.6mm**（两层线）。
- **悬垂**：FDM 45°（P1S 50°，X1C 55°）；树脂 30°。
- **配合间隙**：FDM 紧配合 0.15mm、滑配 0.30–0.40mm；树脂 0.10 / 0.20–0.30mm。
- **零厚度刀刃**：两圆相切、或者孔壁正好压在板边上 —— 审计器会报
  `wall_thickness fail` 且 `min_wall` 接近 0。这是最常见的"看着对、印不出来"。
- **共面相加**：两个实体正好共面地 `add` 起来会得到非流形结果。
  **让它们重叠一小块**再相加。

## 坑（都是实测踩出来的）

| 现象 | 原因 | 解法 |
|---|---|---|
| `unexpected character` | 变量名用了中文 | Sculta-Pipe 的标识符只能用 ASCII |
| `list comprehension: expected loop variable name` | 推导式里元组解包 `[x for (a,b) in l]` | 改成直接构造三元组列表 |
| `add(): expected mesh` | `add()` 不收列表 | 链式 `\| add(a) \| add(b)`；要批量切孔用 `cut(cyl(...), at=[...])` |
| `expected ')', got '['` | 列表不能下标 `x[0]` | 拆成单独的变量 |
| 不报错，但部件是空的 | `p = x[0]` 静默失败 | 同上 —— **这种最坑，一定要查 JSON 里的部件名** |
| `unknown function 'rand'` | 上游文档提过，0.4.6 里没有 | 可用的只有 `sqrt sin cos tan asin acos atan atan2 abs deg rad` + 常量 `pi` |
| `intersect(): empty result` | 两个实体不相交，`intersect` 直接报错把脚本带崩 | 改用 `cut`（体积差就是干涉量） |
| 少了 `for` 语法 | Sculta 没有 `for` 语句 | 用列表推导，或写 `def` 宏 |
| `non-manifold result (NMV>0)` | 两个实体正好共面相加 | 重叠一小块再 `add` |
| 倒角孔被判 `wall_thickness fail`（min 0.2mm） | 倒角和孔壁的交界本来就是零厚度，射线量厚度必然量到 0 | 正常件，在配方里写 `# expect-dfm: wall_thickness` 声明豁免 |
| `sculta-print` 退出码 3 | 这是"审计跑完，结论是不可打印" | **不是错误**，JSON 照样解析 |
| `npm notice` 混进 stdout | npm 的提示 | 解析 JSON 时从第一个 `{` 截到最后一个 `}` |

## 用 Python 驱动

`pipeline/sculta.py` 是方法层封装（只用标准库）：

```python
from pipeline import sculta

obs = sculta.run_eval("examples/fan_mount.sculta", out="out/fan.stl")
obs.is_solid("plate")          # True
obs.size_mm("plate")           # (80.0, 80.0, 3.0)

report = sculta.print_check("out/fan.stl", printer="bambu_x1c")
report["printable"]            # True

sculta.print_export("out/fan.stl", "out/fan.3mf", printer="bambu_x1c")
```

**`only=` 是按件导出的关键**：

```python
sculta.run_eval("examples/enclosure.sculta", out="out/lid.stl", only="lid")
```

### 机构扫掠：`interference_sweep`

机构不能只看静态几何。零件都合法、装配间隙都对，机构照样可能死。
这个函数扫一遍行程，量"运动件"会把"弹性件"推开多少：

```python
sweep = sculta.interference_sweep(
    "_comb",           # 运动件（立杆上的棘齿）
    "_leaf",           # 会被顶开的弹性件（棘爪）
    script=源码,
    move_axis="z",     # 运动件往上走
    move_range=(5.7, 30.7, 0.5),
    flex_axis="x",     # 弹性件往外让位
    flex_range=(0.0, 1.6, 0.2),
)

sweep.push_profile()     # 每个位置要被推开多少
sweep.only_pushes_out()  # False = 被往里压 = 机构锁死
sweep.teeth()            # 扫出几段"被顶开" = 响几次
```

> 干涉体积用 `cut` 算（运动件体积 - 切完的体积），**不用 `intersect`**：
> 两个实体不相交时 `intersect` 直接报 "empty result" 整个脚本挂掉，
> 而"不相交"恰恰是要测的东西。

## 文件

```
SKILL.md               这个文件
SKILL_zh.md            中文版
references/
  print-craft.md       工艺判据：壁厚/悬垂/公差/材料/打印机/摆放/常见失败
  sculta-pipe.md       Sculta-Pipe 语法速查（实测）
  sculta-print.md      DFM 后端用法、3MF 交付、18 个打印机档位
  upstream.md          上游源码地图：出问题该读哪个文件
pipeline/
  sculta.py            方法层：怎么驱动 Sculta / sculta-print
  selftest.py          方法层自检
examples/              参数化配方（Sculta-Pipe）
checks/                运行器：发现配方、跑检查、渲染展示件
run_tests.py           全部检查，一个退出码
out/                   构建产物（gitignored）
```

## 加一个新配方

`examples/<name>.sculta`，一个自包含的 Sculta-Pipe 脚本：

1. 顶部用标量定义参数，配中文注释说明每个参数是什么
2. 头部写 `# expect: 部件名`（多个用逗号分隔）—— 检查器读它
3. 头部写 `# deliver: 打印机, 材料` —— `checks/deliver.py` 会把它
   导成带完整切片器元数据的 .3mf（打印机和材料不猜，没写就不导）
4. 中间变量一律 `_` 前缀，避免泄漏成导出部件
5. 最后一个赋值要是**唯一想要交付的部件**（多件套用 `--scene`）
6. 合法地需要支撑的件，写 `# expect-dfm: bridges`（比如水平悬臂，
   底面天生朝下），检查器会知道这不是设计缺陷

```sculta
units("mm")
# 你的部件
# 参数：
#   w  宽度
# expect: my_part
w = 40
my_part = box(w, w, 10, z0=0) | bevel(vertical, 2, segs=3)
```

加完跑 `python3 run_tests.py`。检查器会自动发现它，
并对它做严格几何校验 + 逐件 DFM 审计。

---

## 可选后端的安装

`sculta-print` 不在 crates.io，也不在 GitHub Release 上，只能自己编：

```bash
git clone https://github.com/wrong-nebula/sculta.git
cd sculta && cargo build --release -p sculta-print   # 约 15 秒，只编 3 个 crate
cp target/release/sculta-print ~/.local/bin/
```

编不了也没关系 —— 前两关（建模 + 严格校验）不依赖它，
只是少一层打印可行性审计。
