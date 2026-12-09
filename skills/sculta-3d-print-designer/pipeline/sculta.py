"""方法层：怎么把 Sculta 跑起来，怎么把结果读回来。

这里只关心 *怎么驱动工具*，不知道任何具体零件长什么样。
零件配方在 ``examples/``，测试运行器在 ``checks/``。

依赖：只用 Python 标准库。不装任何 pip 包。
Sculta 本体通过 npm 拉（``npx -y -p sculta-3d sculta``），零安装。
``sculta-print`` 是可选的 DFM 审计后端，需要单独装，见 :func:`find_print`。
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
from dataclasses import dataclass, field
from pathlib import Path

__all__ = [
    "ScultaError",
    "Observation",
    "Sweep",
    "VERIFIED_SCULTA_VERSION",
    "VERIFIED_PRINT_VERSION",
    "find_sculta",
    "find_print",
    "version",
    "print_version",
    "version_note",
    "run_eval",
    "run_lint",
    "interference_sweep",
    "print_check",
    "print_orient",
    "print_export",
    "spec",
]

NPM_PACKAGE = "sculta-3d"

# 本 skill 的文档和检查是在这两个版本上逐条实测过的。
# 上游更新很快（项目正在改名 Sculta -> Forma），版本对不上时
# :func:`version_note` 会明确提示"哪些行为可能已经变了"。
VERIFIED_SCULTA_VERSION = "0.4.6"
VERIFIED_PRINT_VERSION = "0.4.2"

# 环境变量：指定本地已装好的 sculta / sculta-print 二进制。
ENV_SCULTA = "SCULTA_BIN"
ENV_PRINT = "SCULTA_PRINT_BIN"

# sculta-print 不在 crates.io、也不在 GitHub Release 里，只能自己编。
# 常见的编出来的地方，按顺序找。
_PRINT_CANDIDATES = (
    "./target/release/sculta-print",
    "./target/release/forma-print",
    "../sculta/target/release/sculta-print",
    str(Path.home() / "sculta/target/release/sculta-print"),
    str(Path.home() / "sculta/target/release/forma-print"),
)


class ScultaError(RuntimeError):
    """Sculta 调用失败。"""


@dataclass
class Observation:
    """一次 ``sculta eval`` 的结果。

    ``parts`` 里的每个部件都有 ``watertight`` / ``non_manifold_edges`` /
    ``volume`` / ``bbox_min`` / ``bbox_max`` —— 这些是断言打印质量时用得上的字段。
    """

    ok: bool
    elapsed_ms: float
    parts: dict = field(default_factory=dict)
    warnings: list = field(default_factory=list)
    lint: dict | None = None
    raw: dict = field(default_factory=dict)

    @property
    def text(self) -> str:
        return self.raw.get("text", "")

    def part(self, name: str) -> dict:
        """按名字取一个部件的观测数据。"""
        try:
            return self.parts[name]
        except KeyError:
            raise KeyError(
                f"没有叫 {name!r} 的部件；现有部件: {sorted(self.parts)}"
            ) from None

    def is_solid(self, name: str) -> bool:
        """这个部件是不是一个合法可切的实体。"""
        p = self.part(name)
        return bool(p.get("watertight")) and p.get("non_manifold_edges", 1) == 0

    def size_mm(self, name: str) -> tuple[float, float, float]:
        """部件的包围盒尺寸 (x, y, z)，单位跟模型声明的单位一致。"""
        return tuple(self.part(name).get("size", (0.0, 0.0, 0.0)))

    def volume(self, name: str) -> float:
        return float(self.part(name).get("volume", 0.0))


# ---------------------------------------------------------------- 找可执行文件


def find_sculta() -> list[str]:
    """返回调用 Sculta 的命令前缀。

    优先级：``$SCULTA_BIN`` > PATH 上的 ``sculta`` > ``npx -y -p sculta-3d sculta``。

    最后一条是兜底，也是推荐用法：npm 会把 WASM 版拉到本地缓存，不需要
    编译、不需要 root，跨平台都能用。
    """
    env = os.environ.get(ENV_SCULTA)
    if env:
        return [env]
    found = shutil.which("sculta")
    if found:
        return [found]
    return ["npx", "-y", "-p", NPM_PACKAGE, "sculta"]


def find_print() -> list[str] | None:
    """返回 ``sculta-print`` 的命令，找不到就返回 None。

    它是可选的：没有它，前两个 pipeline（建模 + 校验）照样能跑，
    只是少一层打印可行性审计。

    装法：``git clone https://github.com/wrong-nebula/sculta && cd sculta &&
    cargo build --release -p sculta-print``（大约 15 秒，只编 3 个 crate）。
    """
    env = os.environ.get(ENV_PRINT)
    if env:
        return [env]
    found = shutil.which("sculta-print")
    if found:
        return [found]
    for cand in _PRINT_CANDIDATES:
        p = Path(cand)
        if p.is_file() and os.access(p, os.X_OK):
            return [str(p.resolve())]
    return None


# ---------------------------------------------------------------- 版本


def version() -> str | None:
    """当前实际运行的 Sculta 版本号，拿不到就 None。

    一定要跟文档对得上，所以每次跑之前先看一眼这个。
    """
    try:
        out = _run(find_sculta() + ["--version"], ok_codes=(0, 2)).stdout
    except ScultaError:
        return None
    m = re.search(r"(\d+\.\d+\.\d+)", out)
    return m.group(1) if m else None


def print_version() -> str | None:
    """当前 ``sculta-print`` 的版本号，没装就 None。"""
    base = find_print()
    if base is None:
        return None
    try:
        out = _run(base + ["--version"], ok_codes=(0, 2)).stdout
    except ScultaError:
        return None
    m = re.search(r"(\d+\.\d+\.\d+)", out)
    return m.group(1) if m else None


def version_note() -> str | None:
    """实际版本和本 skill 验证过的版本不一致时，返回一段提醒；一致则 None。

    上游更新很快，所以这一条是**必要的**，不是多余的洁癖：
    CLI 参数、JSON 字段、检查项名字都可能变。本 skill 的文档是快照，
    源码才是 ground truth —— 出问题先读源码，见 ``references/upstream.md``。
    """
    notes = []
    v = version()
    if v is None:
        notes.append("拿不到 Sculta 版本号（`sculta --version` 没成功）。")
    elif v != VERIFIED_SCULTA_VERSION:
        notes.append(
            f"Sculta 版本 {v} ≠ 本 skill 验证过的 {VERIFIED_SCULTA_VERSION}。"
        )

    pv = print_version()
    if pv is not None and pv != VERIFIED_PRINT_VERSION:
        notes.append(
            f"sculta-print 版本 {pv} ≠ 本 skill 验证过的 {VERIFIED_PRINT_VERSION}。"
        )

    if not notes:
        return None
    return (
        "上游版本与本 skill 的文档不一致：\n  - "
        + "\n  - ".join(notes)
        + "\n本 skill 里的 CLI 参数、JSON 字段、检查项名字都可能已经变了。"
        "\n出问题先读源码（references/upstream.md 有一张该读哪个文件的地图），"
        "\n别照着过时的文档硬套。"
    )


# ---------------------------------------------------------------- 跑 Sculta


def _run(
    cmd: list[str],
    stdin: str | None = None,
    ok_codes: tuple[int, ...] = (0,),
) -> subprocess.CompletedProcess:
    try:
        proc = subprocess.run(
            cmd,
            input=stdin,
            capture_output=True,
            text=True,
            timeout=300,
        )
    except FileNotFoundError as exc:
        raise ScultaError(f"找不到可执行文件: {cmd[0]}") from exc
    except subprocess.TimeoutExpired as exc:
        raise ScultaError(f"命令超时: {' '.join(cmd)}") from exc
    if proc.returncode not in ok_codes:
        raise ScultaError(
            f"命令失败 (exit {proc.returncode}): {' '.join(cmd)}\n"
            f"--- stdout ---\n{proc.stdout}\n--- stderr ---\n{proc.stderr}"
        )
    return proc


def _parse_json(proc: subprocess.CompletedProcess) -> dict:
    """从 stdout 里挖出 JSON。

    Sculta 的 JSON 前面可能夹着别的行（比如 npm 的提示），所以从第一个
    ``{`` 开始截，到最后一个 ``}`` 结束。
    """
    text = proc.stdout.strip()
    start = text.find("{")
    end = text.rfind("}")
    if start < 0 or end < 0:
        raise ScultaError(f"没解析出 JSON，原始输出:\n{proc.stdout}\n{proc.stderr}")
    try:
        return json.loads(text[start : end + 1])
    except json.JSONDecodeError as exc:
        raise ScultaError(f"JSON 解析失败: {exc}\n原始输出:\n{text}") from exc


def run_eval(
    script: str | Path,
    *,
    out: str | Path | None = None,
    render: str | Path | None = None,
    view: str = "quad",
    size: int = 512,
    draw: str | Path | None = None,
    scene: bool = False,
    strict: bool = True,
    critique: bool = False,
    unit: str | None = None,
    only: str | None = None,
) -> Observation:
    """跑一个 Sculta-Pipe 脚本。

    ``out`` 支持 .glb/.obj/.stl/.3mf/.step/.blend；``render`` 出 PNG；
    ``draw`` 出 SVG 蓝图。``scene=True`` 导出全部命名部件，默认只导最后一个。

    ``only="某个部件名"``：只导出这一个部件。

    CLI 没有 ``--part`` 参数，导出的是**最后被赋值的部件**。所以要单独导出
    某个部件，就在脚本末尾追加一句 ``_导出用 = 那个部件``，让它成为最后一个。
    这在多件套场景下是必须的 —— 把两个件塞进同一个 STL 去做 DFM 审计，
    会得到"非水密"和"浮空岛"的假警报：它们本来就是两个独立实体。
    """
    cmd = find_sculta() + ["eval", "--json"]
    if strict:
        cmd.append("--strict")
    else:
        cmd.append("--no-strict")
    if critique:
        cmd.append("--critique")
    if scene:
        cmd.append("--scene")
    if unit:
        cmd += ["--unit", unit]
    if out:
        Path(out).parent.mkdir(parents=True, exist_ok=True)
        cmd += ["--out", str(out)]
    if render:
        Path(render).parent.mkdir(parents=True, exist_ok=True)
        cmd += ["--render", str(render), "--view", view, "--size", str(size)]
    if draw:
        Path(draw).parent.mkdir(parents=True, exist_ok=True)
        cmd += ["--draw", str(draw)]

    path = Path(script)
    if isinstance(script, str) and ("\n" in script or len(script) > 4096):
        # 明显是脚本文本而不是路径
        source = script
    elif path.is_file():
        source = path.read_text(encoding="utf-8")
    else:
        source = str(script)
    if only:
        source = f"{source}\n_export_one = {only}\n"
    proc = _run(cmd, stdin=source)
    data = _parse_json(proc)
    return Observation(
        ok=bool(data.get("ok", False)),
        elapsed_ms=float(data.get("elapsed_ms", 0.0)),
        parts=data.get("parts", {}) or {},
        warnings=data.get("warnings", []) or [],
        lint=data.get("lint"),
        raw=data,
    )


def run_lint(script: str | Path, *, unit: str | None = None) -> dict:
    """跑确定性 lint：几何缺陷 + 装配接触关系图。

    返回 ``{"clean": bool, "findings": [...], "contacts": [...]}``。
    """
    cmd = find_sculta() + ["lint", "--json"]
    if unit:
        cmd += ["--unit", unit]
    if isinstance(script, str) and ("\n" in script or len(script) > 4096):
        proc = _run(cmd, stdin=script)
    elif Path(script).is_file():
        cmd.append(str(script))
        proc = _run(cmd)
    else:
        proc = _run(cmd, stdin=str(script))
    return _parse_json(proc)


def spec(topic: str | None = None) -> str:
    """取 Sculta-Pipe 的语言参考（约 485 token）。

    ``topic`` 可选：``deform`` / ``curves`` / ``uv`` / ``remesh`` / ``scene``。
    """
    cmd = find_sculta() + ["spec", "--dialect", "pipe"]
    if topic:
        cmd += ["--topic", topic]
    return _run(cmd).stdout.strip()


# ---------------------------------------------------------------- 机构扫掠


@dataclass
class Sweep:
    """一次"运动件 × 弹性件"的干涉扫掠结果。

    ``matrix[i][j]`` = 运动件走到 ``moves[i]``、弹性件被推开
    ``flexes[j]`` 时，两者重叠了多少体积（mm³）。

    机构对不对，只能这样量：零件都合法、装配间隙都对，机构照样可能死。
    棘爪、卡爪、弹簧臂这些"会被顶开的件"，静态检查全看不出来。
    """

    moves: list[float]
    flexes: list[float]
    matrix: list[list[float]]

    def needed_push(self, i: int, eps: float = 0.02) -> float | None:
        """第 i 个位置，要让两者不打架，弹性件至少得被推开多少。

        返回 None = 推到头还推不开（机构卡死）。
        """
        for dx, vol in zip(self.flexes, self.matrix[i]):
            if dx >= 0 and vol <= eps:
                return dx
        return None

    def push_profile(self, eps: float = 0.02) -> list[float | None]:
        """整条行程上"被推开多少"的曲线。"""
        return [self.needed_push(i, eps) for i in range(len(self.moves))]

    def only_pushes_out(self, tol: float = 1e-6) -> bool:
        """弹性件是不是只能被往外推。

        往里推 = 被夹在运动件和固定件之间 = 机构锁死。
        判据：干涉体积随弹性件外移单调不增。
        """
        for row in self.matrix:
            for a, b in zip(row, row[1:]):
                if b > a + tol:
                    return False
        return True

    def teeth(self, eps: float = 0.02) -> int:
        """扫出来有几段"被顶开"的区间 —— 一般就是响几次。"""
        count = 0
        was_open = False
        for need in self.push_profile(eps):
            is_open = need is not None and need > 0
            if is_open and not was_open:
                count += 1
            was_open = is_open
        return count


def _axis_vec(axis: str, value: float) -> str:
    axis = axis.lower()
    if axis not in ("x", "y", "z"):
        raise ValueError(f"axis 只能是 x/y/z，收到 {axis!r}")
    x = value if axis == "x" else 0
    y = value if axis == "y" else 0
    z = value if axis == "z" else 0
    return f"({x}, {y}, {z})"


def interference_sweep(
    moving: str,
    flexing: str,
    *,
    script: str = "",
    move_axis: str = "z",
    move_range: tuple[float, float, float] = (0.0, 30.0, 0.5),
    flex_axis: str = "x",
    flex_range: tuple[float, float, float] = (-0.2, 1.6, 0.2),
) -> Sweep:
    """扫一遍行程，量"运动件"会把"弹性件"推开多少。

    ``script`` 是建模代码，里面要有 ``moving`` 和 ``flexing`` 两个变量
    （可以是下划线开头的中间件）。

    例：立杆带着棘齿往上走 30mm，棘爪往外推 0~1.6mm，
    每个组合量一次干涉体积。

    实现上用 ``cut`` 而不是 ``intersect``：
    **两个实体不相交时 ``intersect`` 直接报 "empty result"**，
    整个脚本挂掉 —— 而"不相交"恰恰是要测的东西。
    所以用 ``运动件体积 - cut(运动件, 弹性件)体积`` 算干涉。
    """
    m_from, m_to, m_step = move_range
    f_from, f_to, f_step = flex_range
    moves: list[float] = []
    v = m_from
    while v <= m_to + 1e-9:
        moves.append(round(v, 4))
        v += m_step
    flexes: list[float] = []
    v = f_from
    while v <= f_to + 1e-9:
        flexes.append(round(v, 4))
        v += f_step

    chunks = ['units("mm")', script]
    for i, mv in enumerate(moves):
        chunks.append(f"sweep_m_{i} = {moving} | move{_axis_vec(move_axis, mv)}")
        for j, fx in enumerate(flexes):
            chunks.append(
                f"sweep_c_{i}_{j} = cut(sweep_m_{i}, "
                f"{flexing} | move{_axis_vec(flex_axis, fx)})"
            )

    obs = run_eval("\n".join(chunks))
    if not obs.ok:
        raise ScultaError("扫掠脚本跑不起来:\n" + obs.text)

    matrix: list[list[float]] = []
    for i in range(len(moves)):
        base = obs.volume(f"sweep_m_{i}")
        row = []
        for j in range(len(flexes)):
            vol = obs.volume(f"sweep_c_{i}_{j}")
            row.append(max(0.0, base - vol))
        matrix.append(row)
    return Sweep(moves=moves, flexes=flexes, matrix=matrix)


# ---------------------------------------------------------------- 打印可行性


def _print_cmd(sub: str, args: list[str]) -> list[str]:
    base = find_print()
    if base is None:
        raise ScultaError(
            "没找到 sculta-print。它是可选的 DFM 后端，装法:\n"
            "  git clone https://github.com/wrong-nebula/sculta && cd sculta\n"
            "  cargo build --release -p sculta-print\n"
            "或者设环境变量 SCULTA_PRINT_BIN 指向可执行文件。"
        )
    return base + [sub] + args


def print_check(
    mesh: str | Path,
    *,
    printer: str | None = None,
    material: str | None = None,
    heatmap: str | Path | None = None,
    layer_height: float | None = None,
    nozzle: float | None = None,
    detail: str = "summary",
) -> dict:
    """对网格做打印可行性审计。

    返回 ``sculta-print check --json`` 的完整结果，含 ``printable``、
    9 项 ``checks``、``issues`` 和一整套 ``stats``。

    注意：``sculta-print`` 用退出码 3 表示"审计跑完了，结论是印不出来"。
    那是一个结论，不是错误，所以这里照样把 JSON 解析出来返回。
    """
    cmd = _print_cmd("check", [])
    cmd += [str(mesh), "--json", "--detail", detail]
    if printer:
        cmd += ["--printer", printer]
    if material:
        cmd += ["--material", material]
    if heatmap:
        Path(heatmap).parent.mkdir(parents=True, exist_ok=True)
        cmd += ["--heatmap", str(heatmap)]
    if layer_height:
        cmd += ["--layer-height", str(layer_height)]
    if nozzle:
        cmd += ["--nozzle", str(nozzle)]
    return _parse_json(_run(cmd, ok_codes=(0, 3)))


def print_orient(
    mesh: str | Path,
    *,
    printer: str | None = None,
    material: str | None = None,
    out: str | Path | None = None,
    layer_height: float | None = None,
    nozzle: float | None = None,
) -> dict:
    """求一个最优摆放方向。

    代价函数是 ``(悬垂, 浮岛, 支撑体积, 贴床面积, 高度, AMS 换料次数)`` 的加权和。
    """
    cmd = _print_cmd("orient", [])
    cmd += [str(mesh), "--json"]
    if printer:
        cmd += ["--printer", printer]
    if material:
        cmd += ["--material", material]
    if out:
        Path(out).parent.mkdir(parents=True, exist_ok=True)
        cmd += ["--out", str(out)]
    if layer_height:
        cmd += ["--layer-height", str(layer_height)]
    if nozzle:
        cmd += ["--nozzle", str(nozzle)]
    return _parse_json(_run(cmd))


def print_export(
    mesh: str | Path,
    out: str | Path,
    *,
    printer: str | None = None,
    material: str | None = None,
    orient: bool = False,
    modifier: str | None = None,
    thumbnail: bool = True,
) -> dict:
    """导出可直接进拓竹 Studio / OrcaSlicer / PrusaSlicer 的文件。

    ``sculta-print export`` 写出的 3MF 带完整切片器元数据：
    ``Metadata/model_settings.config``（每件 extruder 分配）、
    ``Metadata/project_settings.config``（耗材颜色/类型/温度）、
    ``Metadata/plate_1.json``（排版）、``Metadata/Slic3r_PE_model.config``（Prusa）、
    ``Metadata/plate_1.png``（缩略图）。

    这比 core 的 ``sculta eval --out x.3mf`` 完整得多 —— core 只写网格。
    """
    cmd = _print_cmd("export", [])
    cmd += [str(mesh), "--out", str(out), "--json"]
    if printer:
        cmd += ["--printer", printer]
    if material:
        cmd += ["--material", material]
    if orient:
        cmd.append("--orient")
    if modifier:
        cmd += ["--modifier", modifier]
    if not thumbnail:
        cmd.append("--no-thumbnail")
    Path(out).parent.mkdir(parents=True, exist_ok=True)
    return _parse_json(_run(cmd))
