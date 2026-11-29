"""命令行入口：shot / record / replay / run / crop / check / draft / monitors / editor。"""
from __future__ import annotations

import argparse
import json
import logging
from pathlib import Path

import cv2

from .hotkeys import Hotkeys
from .imgio import imread_u, imwrite_u
from .recorder import Recorder
from .runner import Runner
from .validate import describe_task, validate_task


def _parse_region(text: str) -> tuple[int, int, int, int]:
    parts = tuple(int(v) for v in text.split(","))
    if len(parts) != 4:
        raise argparse.ArgumentTypeError("region 格式: left,top,right,bottom")
    return parts


def cmd_shot(args):
    from .capture import Screen
    frame = Screen(region=args.region, output_idx=args.output_index).grab()
    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    imwrite_u(out, frame)
    h, w = frame.shape[:2]
    print(f"已保存截图 → {out}  尺寸 {w}x{h}")


def cmd_monitors(args):
    from . import monitors
    outputs = monitors.list_outputs()
    if not outputs:
        print("没有检测到显示器")
        return
    print("显示器 / DXGI 输出：")
    for d in outputs:
        print(f"  {d.describe()}  输出序号={d.index} 适配器={d.adapter}")
    l, t, r, b = monitors.virtual_screen()
    print(f"虚拟桌面：({l},{t}) - ({r},{b})  {r - l}x{b - t}")


def cmd_record(args):
    rec = Recorder(out_path=Path(args.output), save_shots=not args.no_shots,
                   shot_dir=Path(args.shot_dir) if args.shot_dir else None)
    rec.start()


def cmd_run(args):
    runner = Runner()
    with Hotkeys(runner.stop_event, runner.pause_event):
        runner.run_file(args.task, loop=args.loop)


def cmd_crop(args):
    img = imread_u(args.image)
    if img is None:
        raise SystemExit(f"图片不可读: {args.image}")
    print("拖框选区后回车/空格确认，ESC 取消")
    x, y, w, h = cv2.selectROI("macrofairy crop", img, showCrosshair=True)
    cv2.destroyAllWindows()
    if w == 0 or h == 0:
        print("已取消")
        return
    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    imwrite_u(out, img[y:y + h, x:x + w])
    print(f"已裁剪 ({x},{y},{w}x{h}) → {out}")


def cmd_draft(args):
    """录制产物 → 任务草稿（默认统一节点模型）。"""
    from .draft import build_draft
    from .unify import UNIFIED_KIND, to_nodes
    out = Path(args.output) if args.output else \
        Path(args.task).with_suffix(".pipeline.json")
    if out.exists() and not args.force:
        raise SystemExit(
            f"已存在同名任务 {out}，没有覆盖。\n"
            f"  草稿是一次性产物，覆盖掉的是你手改过的流程。\n"
            f"  想往已有任务里追加内容，用编辑器的「⚡ 从录制追加」。\n"
            f"  确实要覆盖，加 --force。")
    draft = build_draft(args.task, None, radius=args.radius,
                        threshold=args.threshold, shots_dir=args.shots_dir,
                        timeout_ms=args.timeout_ms)
    new = to_nodes(draft)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(new, ensure_ascii=False, indent=2), encoding="utf-8")
    nodes = new.get("nodes", {})
    print(f"已生成草稿：{len(nodes)} 个节点 → {out}（{new.get('kind')}）")
    for nid, node in list(nodes.items())[:50]:
        cond = node.get("condition") or {}
        items = cond.get("items") or []
        cond_desc = (" ⛨[" + ",".join(i.get("type", "?") for i in items) + "]") if items else ""
        nxt = ", ".join(node.get("next") or []) or "(结束)"
        print(f"  · {node.get('name', nid)}: {(node.get('action') or {}).get('type')}"
              f"{cond_desc} → next=[{nxt}]")
    if draft.get("notes"):
        print(f"※ {draft['notes']}")


def cmd_migrate(args):
    """把旧格式任务（flow / pipeline / replay）迁移成统一节点模型。"""
    from .unify import migrate_file, is_unified
    paths = args.tasks or sorted(str(p) for p in Path("tasks").glob("*.json"))
    for rel in paths:
        path = Path(rel)
        if not path.exists():
            print(f"跳过（不存在）：{rel}")
            continue
        doc, changed = migrate_file(path)
        n = len(doc.get("nodes") or {})
        if changed:
            print(f"已迁移 {rel} → 统一节点模型（{n} 个节点），原文件留了 {path.name}.bak")
        else:
            print(f"已是统一模型：{rel}（{n} 个节点）")


def cmd_check(args):
    from .unify import to_nodes
    path = Path(args.task)
    task = json.loads(path.read_text(encoding="utf-8"))
    if task.get("kind") != "nodes":
        # 旧格式：先在内存里迁移再校验（不落盘）
        task = to_nodes(task)
        print("（这是旧格式任务，下面按统一节点模型校验；"
              "用 macrofairy migrate 可以落盘迁移）")
    for line in describe_task(task, path.parent):
        print(line)
    problems, warnings = validate_task(task, path.parent)
    for w in warnings:
        print(f"  ⚠ {w}")
    if problems:
        for p in problems:
            print(f"  ✗ {p}")
        raise SystemExit(f"发现 {len(problems)} 处问题")
    print("校验通过 ✔")


def cmd_editor(args):
    from .server import serve
    serve(host=args.host, port=args.port, open_browser=not args.no_open)


def main(argv=None):
    logging.basicConfig(level=logging.INFO, format="%(levelname)s %(name)s: %(message)s")
    ap = argparse.ArgumentParser(
        prog="macrofairy", description="按键精灵式自动化：录制 + 屏幕特征感知")
    sub = ap.add_subparsers(dest="cmd", required=True)

    p = sub.add_parser("shot", help="截一张图，验证采集管线")
    p.add_argument("-o", "--output", default="shots/manual.png")
    p.add_argument("-r", "--region", type=_parse_region,
                   help="left,top,right,bottom（全局坐标）")
    p.add_argument("--output-index", type=int, default=None,
                   help="抓第几块屏（macrofairy monitors 可查）")
    p.set_defaults(fn=cmd_shot)

    p = sub.add_parser("monitors", help="列出显示器 / DXGI 输出与缩放")
    p.set_defaults(fn=cmd_monitors)

    p = sub.add_parser("record", help="录制键鼠 → replay 任务（F10 结束）")
    p.add_argument("-o", "--output", required=True, help="输出任务 JSON，如 tasks/login.json")
    p.add_argument("--no-shots", action="store_true", help="不在点击时截屏")
    p.add_argument("--shot-dir", default=None)
    p.set_defaults(fn=cmd_record)

    p = sub.add_parser("replay", help="重放录制任务")
    p.add_argument("task")
    p.add_argument("--loop", type=int, default=1)
    p.set_defaults(fn=cmd_run)

    p = sub.add_parser("run", help="运行 pipeline 任务")
    p.add_argument("task")
    p.add_argument("--loop", type=int, default=1)
    p.set_defaults(fn=cmd_run)

    p = sub.add_parser("crop", help="从截图框选区域裁成识别模板")
    p.add_argument("image")
    p.add_argument("-o", "--output", required=True, help="输出模板路径，如 assets/btn.png")
    p.set_defaults(fn=cmd_crop)

    p = sub.add_parser("draft", help="把 replay 录制产物转成 pipeline 草稿")
    p.add_argument("task", help="replay 任务 JSON")
    p.add_argument("-o", "--output", default=None, help="输出（默认同名 .pipeline.json）")
    p.add_argument("--radius", type=int, default=24, help="模板半边长（像素）")
    p.add_argument("--threshold", type=float, default=0.90, help="匹配阈值")
    p.add_argument("--timeout-ms", type=int, default=5000)
    p.add_argument("--shots-dir", default=None, help="点击截图目录（默认 shots/<任务名>）")
    p.add_argument("--force", action="store_true", help="允许覆盖已存在的输出任务")
    p.set_defaults(fn=cmd_draft)

    p = sub.add_parser("migrate", help="把旧格式任务迁移成统一节点模型（原文件留 .bak）")
    p.add_argument("tasks", nargs="*", help="任务文件（默认迁移 tasks/ 下全部）")
    p.set_defaults(fn=cmd_migrate)

    p = sub.add_parser("check", help="校验任务 JSON 与模板文件")
    p.add_argument("task")
    p.set_defaults(fn=cmd_check)

    p = sub.add_parser("editor", help="启动可视化编辑器（本地 Web）")
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("--port", type=int, default=8777)
    p.add_argument("--no-open", action="store_true", help="不自动打开浏览器")
    p.set_defaults(fn=cmd_editor)

    args = ap.parse_args(argv)
    try:
        args.fn(args)
    except KeyboardInterrupt:
        print("\n已中断")
