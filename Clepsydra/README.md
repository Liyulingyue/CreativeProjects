# 刻漏 Clepsydra

一个能 3D 打印的刻漏：**上壶滴水 → 下壶接水 → 浮子上升 → 机构动作 → 啪**。

用 [`skills/sculta-3d-print-designer`](../skills/sculta-3d-print-designer) 做的 ——
那个 skill 管"能不能印出来"，这个项目管"机构对不对"。

## 两代机构

| | V1（棘齿棘爪） | V2（浮力杠杆，当前） |
|---|---|---|
| 件数 | 4 件 | 5 件 |
| 机构 | 浮筒一升，棘爪被顶开，棘齿走一格 | 倒扣的浮子把杠杆顶平，短段坡度反号，小球滚出去 |
| 要复位吗 | 要，每响一次拨一次棘齿 | 不要，捡球放回卡口就行 |
| 设计推理 | `references/clepsydra.md` | `references/lever-clepsydra.md` |

V2 是当前版本，V1 留着做对照。

## 目录

```
examples/    9 个配方（V1 四件 + V2 五件），Sculta-Pipe 脚本，改顶部标量就能换尺寸
checks/      装配检查 + 机构检查（V1 扫掠法，V2 算式法）
references/  两代机构的设计推理和踩过的坑
```

## 怎么跑

```bash
cd Clepsydra

# 装配 + 机构检查（V2）
python3 -m checks.lever_clepsydra_assembly

# 装配 + 机构检查（V1，走完整程扫掠）
python3 -m checks.clepsydra_assembly

# 单件建模 + 渲染
npx -y -p sculta-3d sculta eval --strict \
    --out out/lever.stl --render out/lever.png \
    --scene examples/lever_clepsydra_lever.sculta
```

检查脚本会调用 skill 里的方法层（`skills/sculta-3d-print-designer/pipeline/`），
所以 `sculta-print` 装了才有 DFM 审计那一关，没装也能跑几何和机构检查。

## 打印

- 材料：PLA，打印机按 P1S 算
- 支撑：杠杆和摆台在配方里声明了 `# expect-dfm: bridges`（球槽的顶、限位销、托板都是天生朝下的面）
- 浮子打出来建议加裙边（brim）：杯口那圈是唯一贴床的地方

装配步骤和玩法在 `references/lever-clepsydra.md` 里。

## 诚实的状态

- **V2 没有实物打印验证过。** 数字是算出来的、几何是查出来的，
  但没有真的印出来跑一遍 —— 水滴的流量、球滚出去的实际落点、
  浮子和杆端面碰面的摩擦，都得上手试。
- V1 的机构问题（棘齿斜面画反了、机构其实是死的）是靠扫掠查出来的，
  见 `references/clepsydra.md`。
- 上游 Sculta（正在改名 Forma）是活的，判据随时会变；
  出问题去读源码，地图在 `skills/sculta-3d-print-designer/references/upstream.md`。
