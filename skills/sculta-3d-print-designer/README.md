# sculta-3d-print-designer

做**能印出来**的 3D 打印件。

底层是 [Sculta](https://github.com/wrong-nebula/sculta)（1.7MB 纯 Rust 建模内核，
`npx` 零安装）。每个件交付前过三道关：

```
Sculta-Pipe 脚本
   ├─ 1. 几何关  sculta eval --strict     水密 / 非流形
   ├─ 2. 工艺关  sculta-print check       壁厚 / 悬垂 / 浮岛 / 贴床 / 间隙 / 换料
   └─ 3. 交付关  sculta-print export      带完整切片器元数据的 .3mf
```

## 快速开始

```bash
# 跑一个配方，零安装
npx -y -p sculta-3d sculta eval --strict \
    --out out/part.stl --render out/part.png --scene examples/fan_mount.sculta

# 跑全部检查（只用 Python 标准库，不装 pip 包）
python3 run_tests.py

# 渲染所有展示件
python3 -m checks.demo out
```

`sculta-print`（打印可行性审计后端）是**可选**的：

```bash
git clone https://github.com/wrong-nebula/sculta.git
cd sculta && cargo build --release -p sculta-print   # 约 15 秒
cp target/release/sculta-print ~/.local/bin/
```

## 目录

| 目录 | 内容 |
|---|---|
| `examples/` | 参数化配方（Sculta-Pipe 脚本），改顶部标量就能换尺寸 |
| `pipeline/` | 方法层：怎么驱动 Sculta / sculta-print，怎么扫机构行程 |
| `checks/` | 运行器：发现配方、跑检查、渲染展示件 |
| `references/` | 工艺判据表、语法速查、DFM 后端用法、上游源码地图 |

## 里面有什么

六个配方，都是**技法样例**（日常物件、单件为主）：

| 配方 | 是什么 |
|---|---|
| `fan_mount` / `vent_grille` / `enclosure` / `cable_clip` / `text_tag` | 单个零件：面板、壳体、卡扣、文字 |
| `insert_boss` | 热熔螺母柱：导入倒角、盲孔深度、柱径下限 |

`examples/` 是**技法表，不是产品目录** —— 让人能抄的只有手法，
不是某个具体产品。多件机构做完整项目时放仓库外面
（本仓库的 `Clepsydra/` 就是），别塞进样例里当模板：
样例会被抄，抄错的是下一批人。

机构怎么查（扫掠 / 平衡条件），见 `SKILL.md` 的
「机构要多一道关」一节；完整实例见 `Clepsydra/`。

## 文档

- `SKILL.md` / `SKILL_zh.md` —— 主文档（AI 读 / 人读）
- `references/print-craft.md` —— 壁厚、悬垂、公差、材料、打印机档位、摆放、常见失败
- `references/sculta-pipe.md` —— Sculta-Pipe 语法速查（实测）
- `references/sculta-print.md` —— DFM 后端与 .3mf 交付
- `references/upstream.md` —— **上游源码地图：出问题该读哪个文件**

## 上游是活的

Sculta（正在改名 Forma）是高频更新的项目。本 skill 的文档是**快照**，
逐条实测 v0.4.6（2026-12）写成。**源码才是 ground truth。**

`run_tests.py` 会在实际版本对不上时打醒目提醒；
`references/upstream.md` 是一张"我要查 X，去读哪个文件"的地图。

这个 skill 不增加任何能力 —— 拿到源码的人都能直接用 Sculta。
它增加的是指导：流程顺序、坑、工艺判据。

## 许可

本 skill 随主仓库走（AGPL-3.0）。Sculta 本身是 GPL-3.0，
以**外部进程**方式调用，不链接、不修改。
