#!/usr/bin/env python3
"""#110: independent real application regression (synthetic documents only).
Runs on a tooling-enabled Nomder binary. Evidence is immutable per output dir.
Example: python3 tests/verify-live-selection-seams.py BINARY NEW_DIR --version VERSION
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy

ROOT = Path(__file__).resolve().parent
H = runpy.run_path(str(ROOT / "verify-format-toolbar.py"))
Inspector, node, key, until, snap = [H[k] for k in ("Inspector","node","key","until","screenshot")]
attach = runpy.run_path(str(ROOT / "live-newline-trace.py"))["attach"]
def private_delete_record(record):
    # Independent closed schema for the existing typed delete event. No
    # clipboard, document, or path text can pass these metadata fields.
    fields=record.get("fields", {})
    counts=set(("model field_model field_rev input_epoch source_rev_before source_rev_after "
                "source_bytes_before source_bytes_after source_anchor_before source_focus_before "
                "visible_anchor_before visible_focus_before source_anchor_after source_focus_after "
                "visible_anchor_after visible_focus_after intent_range_start intent_range_end "
                "block_objects_before block_objects_after coalesced_repeats elapsed_us").split())
    flags={"has_intent_range","repeat"}
    return (set(fields)==counts|flags|{"mode","gesture","outcome"}
            and all(type(fields[k]) is int and fields[k]>=0 for k in counts)
            and all(type(fields[k]) is bool for k in flags)
            and fields["mode"]=="live" and fields["gesture"] in ("delete","backspace","cut")
            and fields["outcome"] in ("accepted","structural","commit_refused"))

BOM = b"\xef\xbb\xbf"

def scenario(binary, out, case, version):
    raw, shown, needle, want, gesture, reverse = case
    out.mkdir()
    doc, clip = out/"Fixture.md", out/"Clipboard.md"
    doc.write_bytes(BOM + raw.encode())
    clip.write_bytes(BOM + b"SINK:")
    a = shown.index(needle)
    b = a + len(needle)
    lo, hi = len(shown[:a].encode()), len(shown[:b].encode())
    sel = [hi,lo] if reverse else [lo,hi]
    def focus_tab(ui, name):
        tab = until(lambda: next((x for x in ui.tree() if x.get("role")=="tab" and x.get("label")==name), None), "missing tab")
        ui.tap(tab["key"])
    def shown_is(ui, text):
        until(lambda: (node(ui,"input") or {}).get("text")==text, "unexpected visible text")
    def check_selection(ui, which):
        until(lambda: (node(ui,"input") or {}).get("selection")==which, "incorrect actual native selection")
    def save(ui, path, text):
        key(ui,"s",cmd=True)
        until(lambda: path.read_bytes()==BOM+text.encode(), "wrong canonical Save bytes")
    def switch(ui, mode, text):
        ui.tap("mode-"+mode);shown_is(ui,text)
    def walk(ui,n):
        key(ui,"Home",cmd=True)
        for _ in range(n):key(ui,"Right")
    docs = [doc,clip] if gesture=="Cut" else [doc]
    with Inspector(binary, out/"host", docs, watching=False, autosave=False,
                   size=(1024,680),scale=1,theme="light",duration=120) as ui:
        ui.rpc("hello",timeout=45)
        attach(ui,out,docs)
        focus_tab(ui,doc.name)
        switch(ui,"live",shown)
        ui.tap("input");walk(ui, b if reverse else a)
        for _ in needle:key(ui,"Left" if reverse else "Right",shift=True)
        check_selection(ui,sel)
        snap(ui,out/"before.png")
        if gesture=="Cut":key(ui,"x",cmd=True)
        else:key(ui,gesture)
        after=shown[:a]+shown[b:]
        shown_is(ui,after);check_selection(ui,[lo,lo]); save(ui,doc,want)
        snap(ui,out/"after.png")
        if gesture=="Cut":
            focus_tab(ui,clip.name);switch(ui,"editor","SINK:");ui.tap("input")
            key(ui,"End",cmd=True);key(ui,"v",cmd=True)
            shown_is(ui,"SINK:"+needle);save(ui,clip,"SINK:"+needle)
            focus_tab(ui,doc.name);switch(ui,"live",after)
        key(ui,"z",cmd=True);shown_is(ui,shown);check_selection(ui,sel);save(ui,doc,raw)
        key(ui,"z",cmd=True,shift=True);shown_is(ui,after);check_selection(ui,[lo,lo]);save(ui,doc,want)
        switch(ui,"editor",want)
    # A new application process with a fresh state directory must decode the
    # *saved* Markdown; an in-memory transient field cannot satisfy this.
    with Inspector(binary, out/"reopen", [doc], watching=False, autosave=False,
                   size=(1024,680),scale=1,theme="light",duration=120) as ui:
        ui.rpc("hello",timeout=45)
        switch(ui,"live",after)
        # Specifically exercise typing at the start of the escaped glyph;
        # do not split its numeric spelling, and one Undo restores exact bytes.
        if out.name=="bold-space-delete":
            ui.tap("input");walk(ui,0)
            ui.rpc("input",{"events":[{"t":0,"type":"type","text":"X"}]})
            shown_is(ui,"X"+after);save(ui,doc,want.replace("&#x20;","X&#x20;",1))
            key(ui,"z",cmd=True);shown_is(ui,after);save(ui,doc,want)
        ui.tap("mode-preview")
        # Preview uses a different Markdown renderer. Check its real rendered
        # text node, not the source field, so raw numeric escapes cannot pass.
        expected_render=after.strip()
        until(lambda:any(n.get("role")=="text" and expected_render in (n.get("text") or n.get("label") or "")
                         for n in ui.tree()), "Preview did not paint decoded text")
        snap(ui,out/"saved-preview.png")
        switch(ui,"editor",want)
        assert doc.read_bytes()==BOM+want.encode()
    logs=list(out.glob("host/state/**/nomder-app.log"))
    assert logs,"structured local logs missing"
    rows=[json.loads(line) for p in logs for line in p.read_text().splitlines() if line.startswith("{")]
    assert any(r.get("event")=="startup" and r.get("fields",{}).get("build_version")==version for r in rows)
    ops=[r for r in rows if r.get("target")=="live_input" and r.get("event")=="delete_intent"]
    assert ops and all(private_delete_record(r) for r in ops)
    assert any(r["fields"].get("outcome")=="accepted" and r["fields"].get("source_rev_before")!=r["fields"].get("source_rev_after") for r in ops)
    return {"gesture":gesture, "selection":sel, "accepted_events":len(ops),
            "undo_redo_exact":True,"reopened_exact":True,"cut_paste_verified":gesture=="Cut"}

def guarded_cut(binary, out, version):
    """A partial verbatim block is still protected, including the clipboard."""
    out.mkdir()
    doc, sink = out/"Guard.md", out/"Keep.md"
    raw="前文 alpha **lead**\n\n左 <b>html</b> 右\n\n后文 *omega* tail\n"
    shown="前文 alpha lead\n\n左 <b>html</b> 右\n\n后文 omega tail\n"
    needle="lead\n\n左"; prior=shown[:shown.index(needle)]
    doc.write_text(raw, encoding="utf-8");sink.write_text("KEEP",encoding="utf-8")
    def tab(ui,name):
        ui.tap(next(n["key"] for n in ui.tree() if n.get("role")=="tab" and n.get("label")==name))
    with Inspector(binary,out/"host",[doc,sink],watching=False,autosave=False,
                   size=(1024,680),scale=1,theme="light",duration=120) as ui:
        ui.rpc("hello",timeout=45);attach(ui,out,[doc,sink])
        tab(ui,sink.name);ui.tap("mode-editor");ui.tap("input")
        key(ui,"a",cmd=True);key(ui,"c",cmd=True)
        tab(ui,doc.name);ui.tap("mode-live");ui.tap("input");key(ui,"Home",cmd=True)
        for _ in prior:key(ui,"Right")
        for _ in needle:key(ui,"Right",shift=True)
        sel=[len(prior.encode()),len((prior+needle).encode())]
        until(lambda:(node(ui,"input") or {}).get("selection")==sel,"guard precondition")
        key(ui,"x",cmd=True)
        ui.rpc("wait",{"idle":True,"timeout":12},timeout=16)
        assert node(ui,"input").get("text")==shown and node(ui,"input").get("selection")==sel
        assert not node(ui,"live-pending")
        key(ui,"s",cmd=True);assert doc.read_bytes()==raw.encode()
        snap(ui,out/"safe-refusal.png")
        tab(ui,sink.name);ui.tap("mode-editor");ui.tap("input")
        key(ui,"End",cmd=True);key(ui,"v",cmd=True)
        until(lambda:(node(ui,"input") or {}).get("text")=="KEEPKEEP","refused Cut changed clipboard")
    rows=[json.loads(line) for p in out.glob("host/state/**/nomder-app.log")
          for line in p.read_text().splitlines() if line.startswith("{")]
    assert any(r.get("event")=="startup" and r.get("fields",{}).get("build_version")==version for r in rows)
    ops=[r for r in rows if r.get("target")=="live_input" and r.get("event")=="delete_intent"]
    assert ops and all(private_delete_record(r) for r in ops)
    assert any(r["fields"]["outcome"]!="accepted" and r["fields"]["source_rev_after"]==r["fields"]["source_rev_before"] for r in ops)
    return {"document_unchanged":True,"clipboard_unchanged":True,"refused_events":len(ops)}

CASES = {
    "bold-space-delete": ("**这是 测试** *内容* 中文。\n","这是 测试 内容 中文。\n","这是","**&#x20;测试** *内容* 中文。\n","Delete",False),
    "italic-space-backspace": ("*还不 错吧* 后文\n","还不 错吧 后文\n","还不","*&#x20;错吧* 后文\n","Backspace",True),
    "nested-cut": ("**这是 *数字*** 中文。\n","这是 数字 中文。\n","这是","**&#x20;*数字*** 中文。\n","Cut",False),
    "list-space-delete": ("- **这是** *内容* 中文。\n","这是 内容 中文。\n","这是","- &#x20;*内容* 中文。\n","Delete",False),
    "punctuation-delete": ("**这是，** *内容* 中文。\n","这是， 内容 中文。\n"," 内容 ","**这是，**&#x4E2D;文。\n","Delete",False),
    "unchanged-control": ("**这是测试** *内容* 中文。\n","这是测试 内容 中文。\n","这是","**测试** *内容* 中文。\n","Delete",False),
}

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("binary",type=Path);p.add_argument("out",type=Path);p.add_argument("--version",required=True)
    args=p.parse_args(); dest=args.out.resolve();dest.mkdir()
    binary=args.binary.resolve()
    report={"version":args.version,"binary_sha256":hashlib.file_digest(binary.open("rb"),"sha256").hexdigest(),"cases":{}}
    for name,case in CASES.items():
        print(name,flush=True)
        report["cases"][name]=scenario(binary,dest/name,case,args.version)
        (dest/"results.json").write_text(json.dumps(report,indent=2))
    report["cases"]["partial-raw-guard"]=guarded_cut(binary,dest/"partial-raw-guard",args.version)
    (dest/"results.json").write_text(json.dumps(report,indent=2))
    print(f"PASS {len(report['cases'])} actual application scenarios")
