#!/usr/bin/env python3
"""Real-app gate: Task/Bullet/Quote on trailing blank lines after lists and quotes."""
import argparse, json, runpy, tempfile
from pathlib import Path

MARK = {
    "task": "- [ ] ",
    "checked-task": "- [x] ",
    "bullet": "- ",
    "number": "1. ",
    "quote": "> ",
    "menu:task": "- [ ] ",
    "menu:checked-task": "- [x] ",
    "menu:quote": "> ",
}

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--red", action="store_true")
    a = p.parse_args(); a.out.mkdir(parents=True, exist_ok=False)
    h = runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
    Inspector, node, key, until, screenshot = [h[k] for k in ("Inspector", "node", "key", "until", "screenshot")]
    norm = lambda s: s.replace("\r\n", "\n")
    checks = 0; failures = []; result = {}

    def text_of(ui): return (node(ui, "input") or {}).get("text") or ""
    def notice_of(ui):
        n = node(ui, "format-notice"); return None if not n else (n.get("text") or n.get("label") or "notice")
    def press(ui, seq):
        for k in seq:
            key(ui, k) if isinstance(k, str) else key(ui, k[0], **k[1])
            ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
    def trigger(ui, action):
        if action.startswith("menu:"):
            ui.tap("format-" + action.split(":")[1])  # direct button; More hidden (#42)
        else:
            ui.tap("format-" + action)
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)

    def case(name, source, downs, actions, eligible, shot=None, width=1440):
        nonlocal checks
        per = {}
        with tempfile.TemporaryDirectory(prefix="nomder-block-after-list-") as tmp:
            t = Path(tmp); doc = t / "Fixture.md"; doc.write_bytes(source.encode())
            with Inspector(a.binary.resolve(), t / "host", [doc], watching=False, autosave=False, scale=1, size=(width, 900), duration=240) as ui:
                ui.rpc("hello", timeout=45); ui.rpc("wait", {"idle": True, "timeout": 20}, timeout=30)
                ui.rpc("input", {"events": [dict(t=0, type="tap", key="mode-editor")]}, timeout=60)
                until(lambda: node(ui, "markdown-format-toolbar"), "no toolbar")
                assert not node(ui, "format-menu-trigger") and not node(ui, "table-actions-trigger"), "hidden More/Table entry is rendered"
                for action in actions:
                    ui.tap("input"); press(ui, [["Home", {"cmd": True}]] + ["Down"] * downs)
                    before = text_of(ui)
                    trigger(ui, action)
                    after = text_of(ui); notice = notice_of(ui)
                    checks += 1
                    if eligible:
                        marker = MARK[action]
                        lines = before.splitlines(keepends=True)
                        # downs is the 0-based line reached from the document start.
                        prefix = "".join(lines[:downs]); current = lines[downs]; rest = "".join(lines[downs + 1:])
                        nl = "\r\n" if current.endswith("\r\n") else ("\n" if current.endswith("\n") else "")
                        want = prefix + marker + nl + rest
                        ok = norm(after) == norm(want) and not notice
                    else:
                        ok = norm(after) == norm(before) and bool(notice)
                    entry = {"before": before, "after": after, "notice": notice, "ok": ok}
                    for _ in range(4):
                        if text_of(ui) == source: break
                        key(ui, "z", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                    entry["undo_restored"] = text_of(ui) == source
                    ok = ok and entry["undo_restored"]; entry["ok"] = ok
                    if not ok: failures.append((name, action, entry))
                    per[action] = entry
                    if shot and action == actions[0]:
                        ui.tap("input"); press(ui, [["Home", {"cmd": True}]] + ["Down"] * downs); trigger(ui, action)
                        screenshot(ui, a.out / shot)
                        for _ in range(4):
                            if text_of(ui) == source: break
                            key(ui, "z", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                assert doc.read_bytes() == source.encode()
        result[name] = per

    logged = "- [x] 天气不错\n\n\n\n## 1. 目标与范围\n"
    # Ctrl+Home then Down 2 lands on the blank line whose successor is also blank.
    case("logged-list-blank", logged, 2, ["checked-task", "task", "bullet", "quote"], not a.red, "logged-list-blank.png")
    case("task-list-blank", "- [x] Done\n- [ ] Next\n\n\n## Heading\n", 3, ["task", "checked-task"], not a.red)
    case("quote-blank", "> Quote\n\n\n## Heading\n", 2, ["task", "quote"], not a.red)
    case("crlf-list-blank", "- [x] 天气不错\r\n\r\n\r\n\r\n## 1. 目标与范围\r\n", 2, ["task", "checked-task"], not a.red)
    case("paragraph-blank-control", "**text**\n\n\n## Heading\n", 1, ["task"], True)
    case("narrow-hidden-entries", logged, 2, [], not a.red, width=580)
    case("interior-blank-refused", "- One\n\n- Two\n", 1, ["task", "checked-task"], False)
    case("blank-before-heading", "- One\n\n## Heading\n", 1, ["task"], not a.red)
    case("blank-before-rule", "**关联事项**\n\n\n---\n", 2, ["task", "checked-task", "quote"], not a.red)
    case("text-line-before-paragraph-refused", "Alpha\nOutside\n", 0, ["quote", "bullet"], False)
    case("unclosed-fence-refused", "```md\ninside\n\n", 2, ["task"], False)

    summary = {"red": a.red, "cases": len(result), "checks": checks, "failed": len(failures),
               "failed_cases": sorted({f[0] for f in failures})}
    (a.out / "result.json").write_text(json.dumps({"summary": summary, "result": result}, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(summary, ensure_ascii=False, indent=2))
    for name, action, entry in failures:
        print("FAIL", name, action, json.dumps(entry, ensure_ascii=False))
    raise SystemExit(1 if failures else 0)

if __name__ == "__main__":
    main()
