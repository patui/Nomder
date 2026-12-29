#!/usr/bin/env python3
"""Real-app gate for #14: structured application log, detailed privacy-safe
operation records, and diagnostics export/clear from Settings. Synthetic data only."""
import argparse, json, runpy, tempfile, time
from pathlib import Path

SENT = "SENTINEL"
SOURCE = "# SENTINEL_HEADING\r\n\r\n- SENTINEL_ONE\r\n- SENTINEL_TWO\r\n\r\nSENTINEL_BODY " + chr(96) + "SENTINEL_CODE" + chr(96) + "\r\n"

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True); p.add_argument("--out", type=Path, required=True)
    a = p.parse_args(); a.out.mkdir(parents=True, exist_ok=False)
    h = runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
    Inspector, node, key, until = [h[k] for k in ("Inspector", "node", "key", "until")]
    checks = []
    def check(name, ok, detail=None):
        checks.append({"check": name, "ok": bool(ok), "detail": detail})
        print(("PASS " if ok else "FAIL ") + name + ("" if detail is None else f" :: {detail}"), flush=True)

    with tempfile.TemporaryDirectory(prefix="NOMDER_PRIVATE_PATH_SENTINEL-") as tmp:
        t = Path(tmp); state = t / "state"; logs = state / "logs"
        doc = t / "SENTINEL_NAME.md"; doc.write_bytes(SOURCE.encode())
        missing = t / "SENTINEL_MISSING.md"
        with Inspector(a.binary.resolve(), t / "host", [doc], watching=False, autosave=False, state=state, size=(1440, 900), scale=1, duration=300) as ui:
            ui.rpc("hello", timeout=45); ui.rpc("wait", {"idle": True, "timeout": 20}, timeout=30)
            log = logs / "nomder-app.log"
            until(lambda: log.exists() and "startup" in log.read_text(), "no structured log with startup")
            check("log file created under isolated profile logs/", log.exists(), str(log.relative_to(state)))

            def tap_until(k, target):
                for _ in range(4):
                    if node(ui, target): return
                    try: ui.tap(k)
                    except Exception: pass
                    time.sleep(0.4); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                until(lambda: node(ui, target), f"{target} not visible")
            tap_until("mode-editor", "format-bold")
            def text(): return (node(ui, "input") or {}).get("text") or ""
            def goto(sub, offset=0):
                ui.tap("input")
                src = text(); i = src.index(sub) + offset
                key(ui, "Home", cmd=True)
                # move caret by walking: use find? simpler: select all then collapse; use repeated Right from start
                for _ in range(i):
                    key(ui, "Right")
                ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            # 1) toolbar bold at plain caret inside SENTINEL_BODY
            goto("SENTINEL_BODY", 3); ui.tap("format-bold"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            applied_text = text()
            # 2) shortcut bold next to inline code backtick: refused
            src = text(); at = src.index(chr(96) + "SENTINEL_CODE")
            goto(chr(96) + "SENTINEL_CODE")
            key(ui, "b", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            refused_notice = (node(ui, "format-notice") or {}).get("text")
            # 3) More-menu italic
            # Heading via the direct H menu (the "More ▾" menu is hidden for now, #42).
            ui.tap("format-heading-trigger"); until(lambda: node(ui, "format-heading-h2"), "no heading menu: " + str([n.get("key") for n in ui.tree() if "format" in (n.get("key") or "")]))
            ui.tap("format-heading-h2"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            # 4) list end Enter, then bold (the #5 scenario)
            goto("SENTINEL_TWO", len("SENTINEL_TWO")); key(ui, "Enter"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            after_enter = text()
            ui.tap("format-bold"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            after_list_bold = text(); list_notice = (node(ui, "format-notice") or {}).get("text")
            # 5) undo in the editable Source editor (Preview is strictly read-only since #252)
            ui.tap("input"); key(ui, "z", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            after_source_undo = text()
            # 5a) mode switches; Cmd/Ctrl+Z in Preview must be refused without touching the source
            ui.tap("mode-split"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            ui.tap("mode-preview"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            key(ui, "z", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            preview_undo_text = (node(ui, "input") or {}).get("text")
            key(ui, "f", cmd=True); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            key(ui, "F3"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            key(ui, "Escape"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            # 5b) #5 scenario in a fresh document: list end, Enter, Bold on the empty item
            lst = t / "SENTINEL_LIST.md"; lst.write_bytes(b"- SENTINEL_ONE\n- SENTINEL_TWO")
            with Inspector(a.binary.resolve(), t / "host-list", [lst], watching=False, autosave=False, state=state, size=(1440, 900), scale=1, duration=300) as li:
                li.rpc("hello", timeout=45); li.rpc("wait", {"idle": True, "timeout": 20}, timeout=30)
                for _ in range(4):
                    if node(li, "format-bold"): break
                    li.tap("mode-editor"); time.sleep(0.4); li.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                until(lambda: node(li, "format-bold"), "list doc toolbar missing")
                li.tap("input"); key(li, "End", cmd=True); li.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                key(li, "Enter"); li.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                entered = (node(li, "input") or {}).get("text")
                li.tap("format-bold"); li.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
                bolded = (node(li, "input") or {}).get("text")
                check("#5 scenario: Enter continued the list and Bold applied on the empty item",
                      entered.replace("\r\n", "\n").endswith("\n- ") and "**text**" in bolded, (entered, bolded))
            # 6) settings: export, clear
            ui.tap("more"); until(lambda: node(ui, "settings"), "no settings item")
            ui.tap("settings"); until(lambda: node(ui, "settings-view"), "settings not open")
            tap_until("settings-system", "settings-export-diagnostics")
            ui.tap("settings-export-diagnostics"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            time.sleep(0.5)
            for _ in range(40):
                reports = sorted(logs.glob("nomder-diagnostics-*.zip"))
                if reports: break
                time.sleep(0.25)
            ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
            check("diagnostics bundle exported from Settings (#204)", len(reports) == 1, [r.name for r in reports])
            status = [n.get("text") for n in ui.tree() if n.get("text") and "Diagnostics bundle" in n.get("text")]
            check("export confirmation notice shown", bool(status), status)
            shot = t / "host" / "settings-diagnostics.png"
            ui.rpc("snap", {"path": str(shot)}, timeout=25)
            import shutil; shutil.copyfile(shot, a.out / "settings-diagnostics.png")
            time.sleep(0.3)
        raw = log.read_text()
        (a.out / "nomder-app.log").write_text(raw)
        reps = sorted(logs.glob("nomder-diagnostics-*.zip"))
        bundle = {}
        if reps:
            import zipfile
            with zipfile.ZipFile(reps[0]) as z:
                check("bundle archive passes zipfile CRC checks", z.testzip() is None)
                bundle = {n: z.read(n).decode() for n in z.namelist()}
            (a.out / "report.json").write_text(bundle.get("report.json", ""))
        lines = [json.loads(l) for l in raw.splitlines() if l.strip()]
        check("every log line is a JSON object with ts/level/target/event",
              all({"ts", "level", "target", "event"} <= set(x) for x in lines), len(lines))
        events = [(x["target"], x["event"]) for x in lines]
        check("startup recorded", ("app", "startup") in events)
        check("session restore recorded", ("session", "session_restored") in events)
        fmt = [x for x in lines if x["target"] == "format" and x["event"] == "editor_command"]
        summary = [{k: x.get("fields", {}).get(k) for k in ("trigger", "action", "planner", "outcome", "reason", "detail", "notice", "prefix_kind", "line", "col", "trailing_spaces", "prev_char_class", "next_char_class", "line_ending", "mode")} for x in fmt]
        (a.out / "format-records.json").write_text(json.dumps(summary, indent=1))
        triggers = {x["fields"].get("trigger") for x in fmt}
        check("toolbar/shortcut/more_menu triggers recorded", {"toolbar", "shortcut", "more_menu"} <= triggers, sorted(map(str, triggers)))
        applied = [x for x in fmt if x["fields"].get("trigger") == "toolbar" and x["fields"].get("action") == "bold"]
        check("toolbar bold applied recorded with planner", applied and applied[0]["fields"].get("outcome") == "applied", summary[:1])
        rej = [x for x in fmt if x["fields"].get("outcome") == "rejected"]
        check("shortcut refusal recorded with reason and notice",
              any(x["fields"].get("trigger") == "shortcut" and x["fields"].get("detail") and x["fields"].get("notice") for x in rej),
              [{k: x["fields"].get(k) for k in ("trigger", "action", "reason", "detail", "notice", "next_char_class")} for x in rej])
        required = ["anchor", "focus", "selection_len", "doc_len", "line", "col", "line_len", "line_ending", "line_blank",
                    "trailing_spaces", "prefix_kind", "prefix_len", "prev_char_class", "next_char_class", "mode",
                    "composing", "read_only", "large_file", "planner", "outcome"]
        check("format records carry full sanitized caret context", fmt and all(all(k in x["fields"] for k in required) for x in fmt),
              [k for k in required if fmt and k not in fmt[0]["fields"]])
        ops = {x["event"] for x in lines if x["target"] == "operation"}
        check("mode switch recorded", "mode_switch" in ops, sorted(ops))
        check("Enter recorded (list continuation applied or native)", ("operation", "enter") in events)
        undo_recs = [x for x in lines if x["target"] == "operation" and x["event"] == "undo"]
        check("undo recorded in the editable Source editor", any(x.get("fields", {}).get("mode") == "source" for x in undo_recs),
              [x.get("fields") for x in undo_recs])
        check("Source undo reverted the last edit", after_source_undo != after_list_bold, None)
        check("Preview undo refused as read-only (#252)", ("preview", "mutation_blocked") in events
              and preview_undo_text in (None, after_source_undo), [e for e in events if e[0] == "preview"])
        check("find recorded", "find_step" in ops)
        check("no SENTINEL document text, names or paths in log", SENT not in raw)
        if bundle:
            r = json.loads(bundle["report.json"]); m = json.loads(bundle["manifest.json"])
            check("bundle report is valid JSON with schema/app/platform/settings/session",
                  r.get("schema") == "nomder-diagnostics/1" and all(k in r for k in ("app", "platform", "settings", "session")))
            check("bundle manifest lists every entry", m.get("schema") == "nomder-diagnostic-bundle/1"
                  and {e["name"] for e in m["entries"]} | {"manifest.json"} == set(bundle), sorted(bundle))
            recs = [json.loads(l) for l in bundle.get("logs/nomder-app.log", "").splitlines() if l.strip()]
            check("bundle log includes detailed format operation records",
                  any(e.get("target") == "format" and "outcome" in e.get("fields", {}) for e in recs), len(recs))
            check("bundle has no SENTINEL text, names or paths", all(SENT not in v and str(t) not in v for v in bundle.values()))
        # clear logs via UI in a second run
        with Inspector(a.binary.resolve(), t / "host2", [doc], watching=False, autosave=False, state=state, size=(1440, 900), scale=1, duration=300) as ui:
            ui.rpc("hello", timeout=45); ui.rpc("wait", {"idle": True, "timeout": 20}, timeout=30)
            ui.tap("more"); until(lambda: node(ui, "settings"), "no settings item")
            ui.tap("settings"); until(lambda: node(ui, "settings-view"), "settings not open")
            for _ in range(4):
                if node(ui, "settings-clear-logs"): break
                ui.tap("settings-system"); time.sleep(0.4)
            until(lambda: node(ui, "settings-clear-logs"), "clear logs button missing")
            before = log.read_text()
            ui.tap("settings-clear-logs"); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20); time.sleep(0.5)
            after = log.read_text()
            check("clear logs truncates the application log", len(after) < len(before) and "startup" not in after, (len(before), len(after)))
            check("clear logs keeps exported bundles", len(list(logs.glob("nomder-diagnostics-*.zip"))) == 1)
        # unwritable log dir must not crash the app
        bad = t / "bad-state"; bad.mkdir(); (bad / "logs").write_text("not a dir")
        with Inspector(a.binary.resolve(), t / "host3", [doc], watching=False, autosave=False, state=bad, size=(900, 600), scale=1, duration=60) as ui:
            ui.rpc("hello", timeout=45); ui.rpc("wait", {"idle": True, "timeout": 20}, timeout=30)
            check("app starts normally when the log location is unusable", node(ui, "more") is not None)
            check("unusable log location left untouched", (bad / "logs").read_text() == "not a dir")
    (a.out / "result.json").write_text(json.dumps(checks, indent=1))
    failed = [c for c in checks if not c["ok"]]
    print(f"{len(checks) - len(failed)}/{len(checks)} checks passed")
    raise SystemExit(1 if failed else 0)

main()
