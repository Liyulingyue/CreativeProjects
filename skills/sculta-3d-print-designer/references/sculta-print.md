# sculta-print：打印可行性后端

`sculta-print` 是 Sculta 的可选打印后端，给出**能不能印**的判定和**怎么摆**的建议，
并导出带完整切片器元数据的文件。

> **安装**：它不在 crates.io，也不在 GitHub Release 上，只能自己编。
>
> ```bash
> git clone https://github.com/wrong-nebula/sculta.git
> cd sculta && cargo build --release -p sculta-print   # 约 15 秒
> cp target/release/sculta-print ~/.local/bin/
> ```
>
> 源码路径 `crates/sculta-print`，被排除在 workspace `default-members` 之外，
> 所以 `cargo build --release` **不会**编它，必须 `-p sculta-print`。

编不了也能用 skill —— 建模和严格校验不依赖它，只是少一层工艺审计。

---

## check：审计

```bash
sculta-print check part.stl --json --printer bambu_x1c --material PETG
```

| 参数 | 说明 |
|---|---|
| `--printer <id>` | 打印机档位，默认 `bambu_p1s` |
| `--material <id>` | 材料，默认 `PLA` |
| `--unit m\|mm\|auto` | 默认 `auto`（从 STL 推断） |
| `--scale <f64>` | 缩放系数 |
| `--heatmap <path.png>` | 出一张按严重度着色的四视图诊断图 |
| `--layer-height <f64>` / `--nozzle <f64>` | 覆盖层高 / 喷嘴 |
| `--detail summary\|compact\|full` | 详细程度 |
| `--include-faces` | 附带逐面数据 |

### 输出

```json
{
  "printable": false,
  "printer_id": "bambu_p1s",
  "material_id": "PLA",
  "checks": {
    "watertight": "pass", "wall_thickness": "fail", "overhangs": "warn",
    "bridges": "pass", "floating_islands": "pass", "build_volume": "pass",
    "bed_adhesion": "pass", "clearance": "pass", "material_and_swaps": "pass"
  },
  "issues": [
    { "check": "wall_thickness", "severity": "Critical",
      "message": "critically thin walls detected: min 0.009 mm < 0.84 mm limit (16 faces)",
      "count": 16, "measured_value": 0.0088, "threshold_value": 0.84 }
  ],
  "stats": {
    "volume_mm3": 5622.75, "volume_cm3": 5.62, "surface_area_mm2": 5095.07,
    "bbox_min_mm": [-40,-40,0], "bbox_max_mm": [40,40,4], "size_mm": [80,80,4],
    "com_mm": [0,0,2], "bed_contact_area_mm2": 1405.69,
    "height_to_width_ratio": 0.05,
    "overhang_face_count": 0, "overhang_area_mm2": 0.0,
    "bridge_face_count": 0, "unsupported_ceiling_count": 0,
    "thin_wall_face_count": 16, "min_wall_measured_mm": 0.0088,
    "floating_island_count": 0,
    "ams_swap_count": 0, "purge_grams": 0.0,
    "total_mass_g": 6.74, "total_time_min": 6.9
  }
}
```

### 退出码

| 码 | 含义 |
|---|---|
| 0 | 审计通过 |
| 3 | **审计跑完了，结论是印不出来** |

**3 不是错误。** 那是结论。解析时按 `(0, 3)` 都当成功，
然后读 JSON 里的 `printable` 字段。`pipeline/sculta.py` 就是这么做的。

---

## orient：求摆放

```bash
sculta-print orient part.stl --json --out oriented.stl
```

代价函数是 `(悬垂, 浮岛, 支撑体积, 贴床面积, 高度, AMS 换料)` 的加权和。
输出里有 `candidates`（全部候选）和 `best`（最优），
每个候选带 `down_direction` / `rotation_deg` / `score` / `printable_fast`。

`--out` 会把转好之后的网格写出来。

---

## export：交付

```bash
sculta-print export part.stl --out part.3mf --printer bambu_x1c --material PETG
```

| 参数 | 说明 |
|---|---|
| `--orient` | 先求最优摆放再导出 |
| `--modifier <part>` | 把某个部件标记成 `modifier_part`（拓竹里的修改器） |
| `--no-thumbnail` | 不写缩略图 |

### 写出的 3MF 里有什么

```
part.3mf
├── [Content_Types].xml
├── _rels/.rels
├── 3D/3dmodel.model              unit="millimeter"，网格 + 材质
└── Metadata/
    ├── model_settings.config     每件的 extruder 分配、modifier_part 标记
    ├── project_settings.config   耗材颜色/密度/类型、喷嘴与热床温度、打印空间、printer_id
    ├── plate_1.json              排版、包围盒、耗材槽、层高
    ├── Slic3r_PE_model.config    PrusaSlicer 的每卷 extruder 映射
    └── plate_1.png               256×256 缩略图
```

拖进拓竹 Studio / OrcaSlicer / PrusaSlicer 就能直接开，
耗材槽会按 `filament_colour[]` 预填。

### 和 core 导出的区别（重要）

| | `sculta eval --out x.3mf` | `sculta-print export --out x.3mf` |
|---|---|---|
| 网格 | ✅ | ✅ |
| `unit="millimeter"` | ✅ | ✅ |
| `Metadata/*.config` | ❌ **没有** | ✅ |
| 缩略图 | ❌ | ✅ |
| 排版 | ❌ | ✅ |

**要完整交付就必须走 `sculta-print export`。**
core 那个只写网格，拓竹打开是没有耗材和参数的。

---

## profiles：档位表

```bash
sculta-print profiles --json
sculta-print profiles --tech fdm --json
```

返回 `printers`（18 个）、`materials`（9 个）、`heat_inserts`（6 个）。

完整数值整理在 `print-craft.md`。
