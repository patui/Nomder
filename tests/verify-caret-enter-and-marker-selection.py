#!/usr/bin/env python3
"""Real-app gate for #5 follow-up: Enter-continued empty items, trailing spaces,
and selections that include block markers. Synthetic source only."""
import argparse, json, runpy, tempfile
from pathlib import Path

INLINE = ["bold", "italic", "strike", "code", "shortcut:b", "shortcut:i"]  # More-menu items are checked at narrow width
WRAP = {"bold": "**{}**", "italic": "*{}*", "strike": "~~{}~~", "code": "`{}`",
        "shortcut:b": "**{}**", "shortcut:i": "*{}*", "menu:strike": "~~{}~~", "menu:code": "`{}`"}
END = ["End", {"cmd": True}]

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True); p.add_argument("--out", type=Path, required=True)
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
        if action.startswith("shortcut:"): key(ui, action.split(":")[1], cmd=True)
        elif action.startswith("menu:"):
            ui.tap("format-" + action.split(":")[1])  # direct button; More hidden (#42)
        else: ui.tap("format-" + action)
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)

    def case(name, source, steps, actions, expect, shot=None, width=1440):
        """expect(action, before) -> expected text after the command, or None for a refusal."""
        nonlocal checks
        per = {}
        with tempfile.TemporaryDirectory(prefix="nomder-issue5-ui-") as tmp:
            t = Path(tmp); doc = t/"Fixture.md"; doc.write_bytes(source.encode())
            with Inspector(a.binary.resolve(), t/"host", [doc], watching=False, autosave=False, scale=1, size=(width, 900), duration=300) as ui:
                ui.rpc("hello", timeout=45); ui.rpc("wait", {"idle": True, "timeout": 20}, timeout=30)
                ui.rpc("input", {"events": [dict(t=0, type="tap", key="mode-editor")]}, timeout=60)
                until(lambda: node(ui, "markdown-format-toolbar"), "no toolbar")
                assert not node(ui, "format-menu-trigger") and not node(ui, "table-actions-trigger"), "hidden More/Table entry is rendered"
                for action in actions:
                    ui.tap("input"); press(ui, steps)
                    before = text_of(ui)
                    trigger(ui, action)
                    after = text_of(ui); notice = notice_of(ui)
                    want = expect(action, before)
                    checks += 1
                    ok = norm(after) == norm(before) and bool(notice) if want is None else norm(after) == norm(want) and not notice
                    entry = {"before": before, "after": after, "notice": notice, "expected": want, "ok": ok}
                    if want is not None and ok and "text" in want:
                        ui.rpc("input", {"events": [dict(t=0, type="type", text="中文")]})
                        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                        typed = text_of(ui); checks += 1
                        entry["typed_cjk"] = typed
                        slot = want.rfind(WRAP[action].format("text"))
                        typed_want = want[:slot] + WRAP[action].format("中文") + want[slot + len(WRAP[action].format("text")):]
                        entry["typed_ok"] = norm(typed) == norm(typed_want)
                        ok = ok and entry["typed_ok"]
                        key(ui, "z", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                    for _ in range(4):
                        if text_of(ui) == source: break
                        key(ui, "z", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                    entry["undo_restored"] = text_of(ui) == source
                    ok = ok and entry["undo_restored"]; entry["ok"] = ok
                    if not ok: failures.append((name, action, entry))
                    per[action] = entry
                    if shot and action == actions[0]:
                        # Re-apply once for the screenshot of the formatted state.
                        ui.tap("input"); press(ui, steps); trigger(ui, action); screenshot(ui, a.out/shot)
                        for _ in range(4):
                            if text_of(ui) == source: break
                            key(ui, "z", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
        result[name] = per

    def appended(action, before): return before + WRAP[action].format("text")
    # Bug A: Enter at the end of a list continues the list with an empty item.
    case("enter-after-unordered", "- One\n- Two", [END, "Enter"], INLINE, appended, "enter-after-list.png")
    case("enter-after-ordered", "1. One\n2. Two", [END, "Enter"], ["bold", "italic"], appended)
    case("enter-after-task", "- [x] One\n- [ ] Two", [END, "Enter"], ["bold", "code"], appended)
    case("enter-after-nested", "- Root\n  - Leaf", [END, "Enter"], ["bold", "strike"], appended)
    case("enter-after-unordered-crlf", "- One\r\n- Two", [END, "Enter"], ["bold", "shortcut:b"], appended)
    case("enter-after-list-narrow-more", "- One\n- Two", [END, "Enter"], ["shortcut:b", "shortcut:i"], appended, width=580)
    case("enter-after-quote", "> Quote", [END, "Enter"], ["bold"], appended)
    # Bug B: caret right after trailing spaces.
    case("trailing-space-list-item", "- One\n- Two ", [END], ["bold", "italic"], appended)
    case("trailing-space-paragraph", "Plain text ", [END], ["bold", "code"], appended, "trailing-space.png")
    case("trailing-space-quote", "> Quote ", [END], ["bold"], appended)
    case("trailing-space-heading", "# Heading ", [END], ["bold"], appended)
    # Bug C: selections that include the line's block marker.
    whole = [END, ["Home", {}], ["End", {"shift": True}]]
    def replaced(prefix, content):
        return lambda action, before: before[:len(before) - len(before.lstrip("\r\n").split("\n")[-1])] + prefix + WRAP[action].format(content)
    case("select-whole-line-list", "- One\n- Two", whole, ["bold", "italic", "code", "shortcut:b"],
         lambda action, before: "- One\n- " + WRAP[action].format("Two"), "select-whole-line-list.png")
    case("select-whole-line-task", "- [ ] Two", whole, ["bold"], lambda a_, b: "- [ ] **Two**")
    case("select-whole-line-quote", "> Quote", whole, ["bold"], lambda a_, b: "> **Quote**")
    case("select-whole-line-heading", "# Heading", whole, ["bold"], lambda a_, b: "# **Heading**")
    case("select-whole-line-nested", "- Root\n  - Leaf", whole, ["bold"], lambda a_, b: "- Root\n  - **Leaf**")
    case("select-marker-only", "- One\n- Two", [END, ["Home", {}], ["Right", {"shift": True}]], ["bold"], lambda a_, b: None)
    # Unsafe contexts stay refused.
    case("unclosed-fence", "```md\ninside\n\n", [END], ["bold", "code"], lambda a_, b: None)
    case("caret-inside-marker", "- One\n- ", [END, ["Home", {}], "Right"], ["bold"], lambda a_, b: None)
    case("thematic-break", "Para\n\n---", [END], ["bold"], lambda a_, b: None)

    summary = {"cases": len(result), "checks": checks, "failed": len(failures),
               "failed_cases": sorted({f[0] for f in failures})}
    (a.out/"result.json").write_text(json.dumps({"summary": summary, "result": result}, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(summary, ensure_ascii=False, indent=2))
    for name, action, entry in failures:
        print("FAIL", name, action, json.dumps(entry, ensure_ascii=False))
    raise SystemExit(1 if failures else 0)

if __name__ == "__main__": main()
