# Sculta-Pipe 语法速查

Z 轴朝上。**默认单位是米**，做 mm 尺寸的件第一行必须写 `units("mm")`。
（`units()` 支持 `m|cm|mm|um|in|ft`。）

一份权威且极简的参考，运行时随时可取：

```bash
npx -y -p sculta-3d sculta spec              # 约 485 token
npx -y -p sculta-3d sculta spec --topic uv   # deform|curves|uv|remesh|scene
npx -y -p sculta-3d sculta spec --gbnf       # GBNF 语法（受限解码用）
```

---

## 骨架

```
units("mm")
name = expr | op | op          # 管道式，一行一步
```

* 多行用 `|` 续行
* **最后赋值的部件**就是默认导出的那一个；`--scene` 导出全部命名部件
* `_` 前缀 = 局部变量，不进 `scene.parts`，不参与 `--scene` 导出
* `del("name")` 删掉一个命名部件
* `def f(a, b=1) = expr` 定义宏
* 列表推导 `[expr for i in range(n)]` ✓，元组解包 ✓，`{...}` 集合字面量 ✗

## 列表的四个坑（0.4.6 实测）

列表看着像 Python，但有四个地方不一样，踩了就出岔子：

| 写法 | 结果 |
|---|---|
| `cut([a, b])` / `add([a, b])` | **报 `expected mesh`** —— 列表不能当布尔操作数 |
| `x = [1,2,3]` 然后 `x[0]` | **解析就报错**（`expected ')', got '['`）—— 不支持下标 |
| `p = x[0]`（单独一行） | **不报错，但部件是空的** —— 静默失败，最坑的一种 |
| `{i for i in range(3)}` | 报 `unexpected character '{'` |

要一次切多个孔，用 `at=` 批量（这个是真能用的）：

```sculta
holes = [(-10,-10,-1), (10,-10,-1), (10,10,-1), (-10,10,-1)]
plate = box(40, 40, 4, z0=0) | cut(cyl(3, 10), at=holes)
```

## 数学

**可用函数**：`sqrt sin cos tan asin acos atan atan2 abs deg rad`

**常量**：`pi`

**没有**（上游文档提过，实际会报 `unknown function`）：`rand clamp pow floor ceil round min max`

加减乘除取模照常：`+ - * / %`。

## 基本体

所有基本体都可以带 `at=(x,y,z)` 或 `at=[(x,y,z),...]`（批量）、`z0=Z`（底面落在 Z）、`rot=(rx,ry,rz)`（度）。

| | 说明 |
|---|---|
| `box(sx, sy, sz)` | 轴对齐盒。**默认居中**，所以 `z0=0` 让它底面落在 Z=0 |
| `cyl(r, h, segs=32, axis=z)` | 圆柱。`segs=6` 是正六边形 |
| `cone(r_top, r_bottom, h)` | 圆台。**第一个参数是顶部半径**，第二个是底部 —— 跟直觉相反，0.4.6 实测 |
| `frustum(w0, w1, h)` | 矩形锥台（梯形柱） |
| `prism(w, d, h)` | 棱柱 |
| `hollow_cyl(r_out, r_in, h)` | 薄壁圆筒 |
| `sphere(r, segs=32)` | UV 球。`rings` 控纬线数 |
| `torus(R, r, segs=32)` | 圆环 |
| `pipe(ro, ri, h)` | 圆管（内外径） |
| `gear(z, m=, h=, bore=)` | 渐开线直齿轮。`z` 齿数，`m` 模数 |
| `revolve([(r,z),...], segs=32)` | 绕 Z 旋转轮廓 |
| `extrude2d([(x,y),...], z0, z1, holes=)` | 拉伸闭合多边形，可带内孔 |
| `loft([(z,[(x,y),...]),...], segs=24)` | 多截面放样 |
| `sheet([[(x,y,z),...],...], t=)` | 由 3D 点网格生成薄板 |
| `thread(r_minor, r_major, pitch, turns)` | 螺旋螺纹（**不产生实体，要自己并上去**；要求 r_minor < r_major） |
| `helix(r_minor, r_major, pitch, turns)` | 螺旋线 |
| `arc_tube(center=, rx=, rz=, start=-90, end=90, r=)` | XZ 平面上的椭圆弧管 |
| `tube([(x,y,z),...], r=)` | 折线扫掠管（至少两个点） |
| `sweep(profile2d, path3d, scale_end=, twist=, closed=)` | 二维截面沿三维路径扫掠 |
| `text3d("TXT", height=, depth=)` | 实体文字（`text` 是它的别名） |
| `load("path.glb|obj|stl")` | 导入网格（**不支持 3mf**） |

## 操作

| | 说明 |
|---|---|
| `add(b, at=)` | 并集（别名 `union`） |
| `cut(b, at=)` | 差集（别名 `sub` `diff`） |
| `intersect(b)` | 交集 |
| `mirror(x\|y\|z)` | 镜像 |
| `array(n, step)` / `pattern_linear(n, step)` | 线性阵列 |
| `radial(n, r=, axis=z)` / `pattern_radial` | 环形阵列 |
| `shell(t, open_top=true)` | 抽壳 |
| `subsurf(levels=1, crease=false)` | Catmull-Clark 细分 |
| `bevel(edges, w, segs=1)` | 倒角，**用语义选择器**：`vertical\|top_rim\|bottom_rim\|outer_rim\|sharp\|all` |
| `extrude(faces, d)` | 拉伸面 |
| `inset(faces, amt, depth=0)` | 内缩面，选择器：`top\|bottom\|sides\|all` |
| `move(x,y,z)` / `rot(rx,ry,rz)` / `scale(sx,sy,sz)` | 变换 |
| `align(x\|y\|z, min\|center\|max, val)` | 对齐 |
| `on(base, gap=0)` | 放到另一个件上面 |
| `align_z0(z)` | 底面对齐到 Z |
| `mat(name, color=(r,g,b), metallic=, roughness=)` | 材质 |
| `color(r,g,b)` | 颜色 |
| `smooth(angle=35)` / `flat()` | 法线 |
| `solidify(t)` | 薄片加厚 |
| `remesh(voxel_size=)` | 体素重网格 |
| `decimate(ratio=, faces=)` / `lod(ratio=, faces=)` | 减面 |
| `bisect(normal=(0,0,1), offset=0.0, clear_inner=false)` | 平面切分 |
| `unwrap()` / `uv(...)` | 展开 UV |
| `group("parent/child", ["a","b"])` | 场景分组 |
| `facts(part)` / `features(part)` | 打印 CAD 事实 |

## 查询

| | 说明 |
|---|---|
| `clearance(a, b)` | 两个件之间的精确 3D 最小距离 + 碰撞判定 |
| `section(part, z)` | 某个 Z 面的 2D 截面：环数、面积、周长、XY 范围 |
| `features(part)` | 编译并缓存 CAD 事实：平面、孔/凸台、对称性、壁厚 |

> **查询结果是打印出来的，不是返回值。**
> `features()` 会打印 `size=[...] wall_min=... wall_p01=... wall_med=...`，
> 但这个数**没法参与脚本里的算术**。
> 要用它做判断，让检查器从观测 JSON 里读（`parts.<名字>.size`）。

---

## 实测过的写法

```sculta
units("mm")

# 列表推导：三元组列表直接构造
holes = [(-off,-off,hz), (off,-off,hz), (off,off,hz), (-off,off,hz)]

# 批量切孔：一次 cut 多个刀具体，比链式快也干净
plate = box(80, 80, 3, z0=0)
  | cut(cyl(4.3/2, 13), at=holes)

# 斜切的长圆孔：旋转过的 box 当刀具体
corner = 40 - 7
slots = [(-corner,-corner,hz), (corner,-corner,hz), (corner,corner,hz), (-corner,corner,hz)]
plate = plate | cut(box(10, 4.3, 13, z0=0) | rot(0,0,45), at=slots)

# 抽壳：底板 + 四壁，顶部开口
body = box(60, 40, 20, z0=0) | shell(2, open_top=true)

# 圆环（轴沿 Y）：截面在 XZ 平面
ring = cyl(4.6, 10, axis=y, at=[(0,0,6.6)])
  | cut(cyl(3, 20, axis=y, at=[(0,0,6.6)]))

# 布尔并不接受列表，链式写
body = body | add(a) | add(b) | add(c)

# 两个实体共面相加会得到非流形结果 —— 重叠一小块
clip = base | add(ring | move(0, 0, -1))

# 一次切多个孔：用 at= 批量，不要用列表当操作数
holes = [(-off,-off,hz), (off,-off,hz), (off,off,hz), (-off,off,hz)]
plate = box(80, 80, 3, z0=0) | cut(cyl(4.3/2, 13), at=holes)

# 螺纹：r_minor 必须小于 r_major，而且螺纹本身不是实体
nut = cyl(8, 10, z0=0) | cut(cyl(3.2, 12, z0=-1) | add(thread(3.0, 3.1, 2, 4)))
```

---

## 怎么自己核对这份表

这份表是**快照**，工具才是 ground truth。核对的办法是故意写错：

```bash
npx -y -p sculta-3d sculta eval --strict <<< 'units("mm")
zz = zzz(1)'
```

报错信息里会列出**全部可用函数名**：

```
zzz(): unknown function 'zzz' (did you mean 'zzz'?);
accepted: box, cyl, cylinder, prism, cone, frustum, sphere, torus, revolve, ...
```

每个函数的用法也一样，参数给错了就会打印 usage：

```
prism(): missing argument 'h' (pos 2)
thread(): thread requires finite 0 < r_minor < r_major
sweep(): missing 2D profile (usage: sweep(profile2d, path3d, scale_end=1.0, ...))
```

`checks` 里有一条测试专门盯这张表：文档里写的每个函数名，
必须真的在 `accepted:` 列表里；写着"没有"的那几个，必须真的不在。
上游升级改了函数集，测试就会红。

---

## CLI

```
sculta eval [--scene] [--out FILE] [--render PNG] [--view VIEW] [--size PX]
             [--draw SVG] [--unit UNIT] [--strict|--no-strict] [--critique]
             [--raw-box] [--json] [--dialect pipe|compact] [file|-]
sculta lint [--unit UNIT] [--strict|--no-strict] [--raw-box] [--json]
             [--dialect pipe|compact] [file|-]
sculta render [--scene] [--size PX] [--view quad|front|back|right|left|top|iso] --out PNG [file|-]
sculta draw [--scene] --out SVG [file|-]
sculta spec [--dialect pipe|compact] [--topic deform|curves|uv|remesh|scene] [--gbnf]
sculta mcp
sculta version | --version | -V
```

`--view` 可选：`quad|front|back|right|left|top|iso`，默认 `quad`（四视图）。

退出码：`0` 成功，`1` 脚本/IO/导出错误，`2` 用法错误，`3` 严格模式检查失败。

`--out` 能写的格式：`.glb .obj .stl .3mf .step .blend`
（`.3mf` 只有网格 —— 完整元数据要用 `sculta-print export`）。

### `--json` 输出

```json
{
  "ok": true,
  "elapsed_ms": 11.89,
  "parts": {
    "body": {
      "watertight": true, "non_manifold_edges": 0, "non_manifold_verts": 0,
      "consistent_winding": true, "components": 1,
      "volume": 28800.0, "surface_area": 7200.0,
      "bbox_min": [-30,-20,0], "bbox_max": [30,20,12], "size": [60,40,12],
      "tags": {"top": 1, "bottom": 1, "side": 4}
    }
  },
  "warnings": [],
  "lint": {"clean": true, "findings": [], "contacts": []},
  "text": "OK [11.89ms] parts=2 unit=mm ..."
}
```

`text` 里有给人看的一行摘要，还包括 `query:` 开头的查询结果。

---

## MCP 模式

```bash
npx -y -p sculta-3d sculta-mcp     # 4 个工具
```

| 工具 | 作用 |
|---|---|
| `eval({code, strict?, out?[]})` | 跑脚本，返回 ~100 token 的差分摘要；`out[]` 可在一次调用里建模+渲染+导出 |
| `inspect({part?, topic?, lint?})` | 读场景不改动；`part` 拿单个部件的 CAD 事实；`lint` 跑确定性 lint |
| `tx({action, tag?})` | `checkpoint` / `rollback` / `undo` / `reset` |
| `export({path, part?, scene?, size?})` | 导出 glb/step/3mf/stl/obj/svg/png |

MCP 里 `eval` 的标量会跨调用保留；`inspect` 有 CLI 没有的功能
（`sculta inspect` 这个 CLI 子命令在 0.4.6 里**不存在**）。
