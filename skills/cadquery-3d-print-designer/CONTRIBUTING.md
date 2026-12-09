# Contributing to `cadquery-3d-print-designer`

This skill is a **library of parametric part generators**, not a collection of
one-off scripts. The rule for what belongs in the skill is simple:

> A generator takes plain numbers and returns a verified, watertight solid.
> Anything that only makes sense for one specific part, one specific print, or
> one specific session does not belong here.

Read this before adding a file, moving a file, or deleting one.

---

## The three directories

The split is one of **abstraction level**, not of generality:

| directory | layer | what it is | who uses it |
| --- | --- | --- | --- |
| `pipeline/` | **the method layer** | code about *how* to work with geometry: manifold verification, the PyVista renderer, the 3MF unpack/splice/repack round-trip, the lattice maths | the AI, when it needs to verify, preview, or splice geometry |
| `examples/` | **the part layer** | code about *what* to make: one parameterised recipe per family of parts, each file a complete generator *plus* its own checks *plus* its own demo | the AI, as a template for writing a new generator |
| `checks/` | the runners | discovery and execution — pure mechanism, no part knowledge at all | the AI and a human, to run the checks and eyeball the parts |

The one-line test: **would this code still make sense for a completely
different part?** If yes, it is method — `pipeline/`. If it encodes one
family's shape, it is a part — `examples/`.

`three_mf.py` is a core capability of this skill — it would be wrong for it
to live in a folder called `examples`. The table-tennis paddle is *not* a
core capability; it is a worked example.

### The dependency points one way

```
checks/     the runners          ──▶  examples/   the part layer
                                   ──▶  pipeline/   the method layer
examples/   the part layer            ──▶  pipeline/   the method layer
```

**`examples/` contains nothing but self-contained generators.** No file in it
imports another file in it. Each one carries:

* the generator itself,
* its own checks, as module-level `t_*` functions,
* a `demo(outdir)` function that renders its showcase.

That means you can copy any one generator out of the repo and you have
copied the generator *and* the proof that it works *and* a way to see it.
It also means there is no registry: `checks/` discovers the generators by
convention — a module with a `demo()` is a generator — so **adding a
generator means adding one file and touching nothing else**.

`pipeline/` is a **leaf**. No module in it may import `examples/` — not at
runtime, not in a test, not in a demo. The method layer has to be testable
without dragging in any single part:

| want to check | put it in |
| --- | --- |
| the lattice maths, the volume oracle, the manifold gate, the renderer | `pipeline/selftest.py` |
| that a part recipe returns a verified watertight solid | that part's own file, as `t_*` functions |

The oracle is checked against a solid built by the method layer's own
`slotted_plate()`, so the method proves itself without a part in sight. The
part tests then prove the parts on top of a method layer that is already
known good.

`run_tests.py` at the skill root runs all the suites and returns one exit
code.

There is deliberately **no `__init__.py`**. All three directories are
implicit namespace packages, so imports are explicit about where a thing
lives:

```python
from pipeline.core import verify
from pipeline.render import render
from pipeline.three_mf import load
from examples.grid_panel import grid_panel
from checks._discover import generators
```

The skill root must be on `sys.path` for this to work — run from the skill
directory, or add it to `PYTHONPATH`.

---

## What belongs in `pipeline/`

### 1. The method layer

Code the part recipes need in order to do their job, and that is not specific
to any one part:

- `core.py` — lattice layout, manifold verification, analytic volume
- `render.py` — the PyVista multi-view renderer
- `three_mf.py` — the 3MF unpack / splice / repack engine
- `_testing.py` — the tiny harness the two self-test suites share

These are imported by the part layer, so they must stay dependency-light and
must not import the examples back.

### 2. A self-test of the method layer

`selftest.py` and `three_mf_selftest.py` prove the method layer actually
works. They build their fixtures from plain CadQuery, never from an example,
so that the leaf-layer rule holds.

### 3. A demo of the 3MF engine

`three_mf_demo.py` shows the unpack → modify → repack round-trip. Its
"grille" is built from plain CadQuery for the same reason.

---

## What belongs in `examples/`

### 1. A parametric part recipe

The part layer. It must have **all** of these properties:

| property | why |
| --- | --- |
| Takes plain numbers (a `@dataclass` spec) | so the AI can call it from a description, and a human can call it from a script |
| Returns a verified watertight solid | `verify()` is called inside the generator, not by the caller |
| Is independent of the chassis / the task | it only knows how to make *one* good part |
| Has a `validate()` that rejects impossible input | a bad spec should raise `ValueError`, not produce a broken solid |
| Is deterministic | same numbers → same solid, every time |
| Is documented with a docstring + a parameter table | the AI reads this to decide whether to use it |
| Imports no other file in `examples/` | a generator is a unit you can copy out on its own |
| Carries its own `t_*` checks | **a generator without a test is a liability** — the next person to touch it has no way to know what "correct" looked like |
| Carries its own `demo(outdir)` | that is how `checks/` finds it; a generator that cannot show itself does not get rendered |

### 2. Demonstrates a technique worth copying

A part recipe earns its place by teaching a technique. The current seven each
show something different:

| example | technique |
| --- | --- |
| `grid_panel.py` | lattice layout + analytic-volume cross-check |
| `ribbed_plate.py` | keeping a grid one solid |
| `hanger_hook.py` | sweeping a cavity along a curve |
| `blade.py` | width profile → PCHIP spline, mitred inward offset |
| `paddle.py` | a multi-part assembly with a dovetail joint |
| `longcat_logo.py` | SVG path parsing, colour splits, a domed 3D head |
| `lego_baseplate.py` | a grid of bosses fused onto a plate, concave fillet + top chamfer |
| `lego_battery_holder.py` | mixed-diameter pockets in a symmetric pyramid, row pitch derived from the cell offsets |

**If your new example does not teach a technique, it does not need to be here.**

---

## What does NOT belong anywhere in this skill

### 1. One-off scripts

A script that builds *one specific thing* for *one specific request* is not a
generator. It has no reuse value and it dilutes the library.

**Do not add:** `bracket_for_the_nuc_on_my_desk.py`,
`render_the_thing_the_user_asked_for.py`.

**Instead:** write the build script in this skill's `out/` directory — it is
gitignored, it never enters the repo, and the skill stays untouched.

| the part | where the code goes |
| --- | --- |
| any new part, the first time | `out/<name>.py`, not committed |
| the same part again, a different size | edit that `out/` script; it is still a script |

**Promotion is decided after the part exists, not before.** Build it in `out/`,
look at the result, and only then ask whether it has earned a permanent place.
Promote it to `examples/<name>.py` when **both** hold:

- the method generalises — the next request of this kind wants a different
  size, a different mount or a different print, and this script would still
  be the right starting point;
- it teaches a technique worth copying — a sweep along a curve, a mitred
  rim, a mixed-diameter pocket layout, a colour split.

A promoted generator also owes the repo its three-part payload — the
generator, its own `t_*` checks, its own `demo(outdir)` — plus a row in the
examples table in `SKILL.md` and `SKILL_zh.md`. `python run_tests.py` must
pass before the promotion counts as done.

Getting this wrong is expensive in both directions: a one-off script promoted
into `examples/` adds dead weight to a library meant to stay small, and a
reusable generator buried in `out/` forever means the next request rebuilds it
from scratch. Most work stays in `out/`; `examples/` is the small, curated
minority — the pieces kept as reference, not a dumping ground.

### 2. Versioned copies of the same generator

`longcat_logo_v2.py`, `longcat_logo_v3.py`, `longcat_logo_v4.py`, … are six
files that each contain a near-copy of the same SVG parsing, the same
`save_split`, and a slightly different head. That is not six generators; it
is one generator with a messy history.

**Rule:** when a design evolves, **fold the new build into the same file** as a
new function (`longcat_logo()`, `longcat_logo_split()`, `longcat_logo_3d()`),
or replace the old function. Do not add a `_v5` file.

The only exception is when two builds are genuinely different products that
will be maintained separately — e.g. `blade.py` and `paddle.py`: a one-piece
blade and a quick-release paddle are different things, not versions.

### 3. Generated output

`out/` is **not** source. It is build output: STLs, PNGs, 3MFs — plus, when a
request is genuinely one-off, the throwaway build script that produced them.
It is gitignored, and it should never be committed.

**Do not add:** anything under `out/`, any `.stl`, any `.png`, any `.3mf`.

The default landing place for *everything* is `out/`. A file that has not been
promoted belongs there — build output and build script side by side, so a
one-off request leaves the repo exactly as it found it.

### 4. Rendering scripts that only wrap one generator

`longcat_assembly_render.py` existed only to render the longcat parts in
colour. That is what `render()` is for. If you need a special render, write
it as a short script in the user's project, or extend `render()` with a flag.

### 5. Documentation that belongs in `SKILL.md`

The skill's behaviour, pitfalls, and usage patterns go in `SKILL.md` (English,
for the AI) and `SKILL_zh.md` (Chinese, for humans). The code directories are
code.

**SKILL.md is loaded into the AI's context.** Every line costs tokens for
every user. A worked example that only one person cares about belongs in that
example's docstring, not in the skill's main document.

---

## File inventory

| file | kind | keep? |
| --- | --- | --- |
| `pipeline/core.py` | method layer | yes |
| `pipeline/render.py` | method layer | yes |
| `pipeline/three_mf.py` | method layer | yes |
| `pipeline/_testing.py` | shared test harness | yes |
| `pipeline/selftest.py` | method-layer self-test | yes |
| `pipeline/three_mf_selftest.py` | method-layer self-test | yes |
| `pipeline/three_mf_demo.py` | method-layer demo | yes |
| `checks/_discover.py` | generator discovery | yes |
| `checks/selftest.py` | runs every generator's own checks | yes |
| `checks/demo.py` | renders every generator's showcase | yes |
| `run_tests.py` | runs all the suites, one exit code | yes |
| `examples/grid_panel.py` | part recipe | yes |
| `examples/ribbed_plate.py` | part recipe | yes |
| `examples/hanger_hook.py` | part recipe | yes |
| `examples/blade.py` | part recipe | yes |
| `examples/paddle.py` | part recipe | yes |
| `examples/longcat_logo.py` | part recipe (3 builds) | yes |
| `examples/lego_baseplate.py` | part recipe | yes |
| `examples/lego_battery_holder.py` | part recipe | yes |
| `examples/selftest.py` | generator self-test index | **removed** — the checks moved into each generator |
| `examples/demo.py` | generator demo index | **removed** — the demo moved into each generator |
| `out/` | build output | **gitignored** |
| `longcat_logo_v2/v3/v4/v5/v6.py` | versioned copies | **merged into `examples/longcat_logo.py`** |
| `longcat_demo*.py` | one-off scripts | **removed** |
| `longcat_assembly_render.py` | one-off render wrapper | **removed** |
| `generators/__init__.py` | package re-export shim | **removed** — namespace packages, explicit imports |

---

## Adding an example: checklist

1. **Is it reusable?** If you cannot name a second situation where it would be
   useful, it does not belong here — it stays in `out/`.
2. **Does it teach a technique?** If it is just "another part", it is noise.
   Both of these are promotion criteria, applied *after* the part is built:
   see "One-off scripts" above.
3. **Does it take a spec?** Plain numbers in, solid out. No globals, no
   reading a config file, no depending on the current working directory.
4. **Does it call `verify()`?** One solid, one shell, valid BRep. If it
   returns a multi-solid result (like the two eyes), use
   `verify(..., require_solid=False)` and say why in a comment.
5. **Does it validate?** `spec.validate()` raises `ValueError` on impossible
   input, before any geometry is built.
6. **Is it deterministic?** No randomness, no time, no network.
7. **Does it have a docstring?** What it is, what the parameters mean, what
   technique it demonstrates, and a short example.
8. **Is there a test?** Add `t_*` functions to the generator's own file. They
   are discovered by `checks/selftest.py` — there is no list to register in.
9. **Does it have a `demo(outdir)`?** That is how `checks/demo.py` finds it and
   renders it. Keep it short: one render per part, not one render per
   parameter sweep.
10. **Is it documented?** One row in the examples table in `SKILL.md` (and
    `SKILL_zh.md`). Do **not** add a whole section unless the example teaches
    something the AI will need at design time.
11. **Did you run the tests?** `python run_tests.py` (engine + generator +
    3MF suites) must pass, and `python -m checks.demo` must render it.

---

## Removing something: checklist

1. **Is anything importing it?** `grep -rn "<module>" pipeline/ examples/ checks/`.
2. **Is it referenced in a docstring?** `grep -rn "<name>" pipeline/ examples/ checks/`.
3. **Does it still have `t_*` checks?** If the file is going away, its checks
   go with it — nothing else references them.
4. **Does it still have `demo()`?** Same: `checks/` discovers generators by
   convention, so deleting the file is all it takes.
5. **Is it in `SKILL.md` / `SKILL_zh.md`?** Remove the row or section.
6. **Did you run the tests?** Both self-tests must pass after the removal.

---

## The two hard rules

1. **A generator must be watertight.** Not "mostly watertight", not "watertight
   after a repair pass". If OCCT's tessellation leaves a crack (the sphere
   pole is the classic case), build the shape differently — loft closed wires.
2. **A generator must not depend on another generator's internals.** Use the
   public function or the method layer. If two part recipes need the same helper,
   lift the helper into `pipeline/core.py` or into the module that owns the
   concept (e.g. `_logo_polygons` lives in `examples/longcat_logo.py`, not in
   `core.py`).

Break either rule and the skill becomes a pile of scripts that only the
original author can run.
