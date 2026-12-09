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
| `pipeline/` | 方法层：怎么驱动 Sculta / sculta-print |
| `checks/` | 运行器：发现配方、跑检查、渲染展示件 |
| `references/` | 工艺判据表、语法速查、DFM 后端用法 |

## 文档

- `SKILL.md` / `SKILL_zh.md` —— 主文档（AI 读 / 人读）
- `references/print-craft.md` —— 壁厚、悬垂、公差、材料、打印机档位、摆放、常见失败
- `references/sculta-pipe.md` —— Sculta-Pipe 语法速查（实测）
- `references/sculta-print.md` —— DFM 后端与 .3mf 交付

## 许可

本 skill 随主仓库走（AGPL-3.0）。Sculta 本身是 GPL-3.0，
以**外部进程**方式调用，不链接、不修改。
