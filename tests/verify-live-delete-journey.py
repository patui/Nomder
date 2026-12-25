#!/usr/bin/env python3
"""#107 real long-document user journey. Default fixture is synthetic.
A separately authorized private copy may be supplied; never archive that
fixture, its screenshots, text/error trace, or logs in public evidence.
No prior missing user edits are reconstructed; the explicit test addition
is appended to a COPY.
"""
import argparse,hashlib,json,runpy,time,traceback,os
from pathlib import Path

def sha(data):return hashlib.sha256(data).hexdigest()
def synth():
    parts=["# Synthetic native editor journey\n\n"]
    table="| State | Label | Detail |\n| --- | --- | --- |\n| `one` | Entry | 中文可见表格 |\n| `two` | Entry | Repeated |\n| `three` | Final | Original |\n\n"
    for i in range(4):
        parts.append(f"## Section {i}\n\n"+table)
        for j in range(22):
            parts.append(f"Paragraph {i}-{j}. "+"Unchanged long mixed source 中文👩‍💻; exact byte identity. "*6+"\n\n")
        parts.append("```rust\nfn sample() {}\n```\n\n- [x] A completed task\n- [ ] Another task\n\n")
    return "".join(parts).encode()

def run(binary,helpers,out,fixture,baseline,expected_version,elf_sha):
    out.mkdir(mode=0o700);assert sha(binary.read_bytes())==elf_sha and expected_version.encode() in binary.read_bytes()
    H=runpy.run_path(str(helpers/"verify-format-toolbar.py"))
    Inspector,node,key,until,screenshot=[H[k] for k in ("Inspector","node","key","until","screenshot")]
    attach=runpy.run_path(str(helpers/"live-newline-trace.py"))["attach"]
    original=fixture.read_bytes() if fixture else synth()
    original_sha=sha(original)
    assert len(original)<256*1024
    # Deliberate independent suffix for a plain terminal editing row, not a
    # guess about user's unknown edited bytes. Existing document is copied.
    sep=b"\n\n" if not original.endswith(b"\n") else b"\n"
    anchor=b"Nomder diagnostic anchor"
    raw=original+sep+anchor
    p=out/"Journey.md";p.write_bytes(raw);os.chmod(p,0o600)
    record=dict(exact_version=expected_version,elf_sha256=elf_sha,original_content_sha256=original_sha,
                appended_test_bytes=len(sep+anchor),source_bytes=len(raw),private=fixture is not None)
    def idle(ui):ui.rpc("wait",dict(idle=True,timeout=12),timeout=16)
    def ev(ui,**kw):ui.rpc("input",dict(events=[dict(t=0,**kw)]),timeout=35)
    def field(ui):return until(lambda:node(ui,"input"),"native main field missing",seconds=18)
    def save(ui,want):
        key(ui,"s",cmd=True);until(lambda:p.read_bytes()==want,"exact source Save did not reach expected SHA",seconds=20)
    def screen(ui,name):return screenshot(ui,out/(name+".png"))
    with Inspector(binary,out/"host",[p],watching=True,autosave=False,size=(1120,860),scale=1,theme="light",duration=300)as ui:
        ui.rpc("hello",timeout=45);observe=attach(ui,out,[p])
        ui.tap("mode-split");until(lambda:(node(ui,"input")or{}).get("label")=="Markdown source","Split editor did not mount");screen(ui,"actual-split")
        ui.tap("mode-live");until(lambda:"Live Markdown editor" in (node(ui,"input")or{}).get("label",""),"Live input did not mount")
        idle(ui);screen(ui,"actual-live-entry")
        # Real bounded wheel steps and pointer, not text offset injection.
        cell=None
        for i in range(100):
            tree=ui.tree()
            # The outer pane includes status/other chrome, which is not
            # pointer-addressable document space. Require the actual child
            # scroll viewport and a complete in-clip target row.
            viewport=next((n for n in tree if (n.get("key")or"").startswith("live-rows-scroll-") and not (n.get("key")or"").endswith("-scroll-area") and n.get("opacity",1)>.5),None)
            if viewport is None:viewport=node(ui,"live-viewport")
            x,y,w,h=viewport["rect"]
            candidates=[n for n in tree if (n.get("key")or"").startswith("live-table-cell-") and n.get("role")=="cell" and n.get("opacity",1)>.5]
            target=[n for n in candidates if n["key"].endswith("-3-1") and y+12<=n["rect"][1] and n["rect"][1]+n["rect"][3]<=y+h-32]
            if target:cell=target[0];break
            ev(ui,type="wheel",x=x+w*.74,y=y+h*.65,dy=-720,precise=True);idle(ui)
        assert cell,"No visible target native table cell found through real scroll"
        x,y,w,h=cell["rect"];ev(ui,type="tap",x=x+w*.52,y=y+h*.5);idle(ui)
        ci=until(lambda:node(ui,cell["key"]+"-input"),"native cell not activated")
        assert ci.get("focused") and ci.get("selection") is not None
        record["actual_cell"]=dict(key=cell["key"],selection=ci["selection"],rect=ci["rect"])
        screen(ui,"actual-native-table-cell")
        key(ui,"Escape");idle(ui)
        ui.tap("input");key(ui,"End",cmd=True);idle(ui)
        before=field(ui);assert before["text"].endswith(anchor.decode())
        at=len(before["text"].encode());assert before["selection"]==[at,at]
        key(ui,"Enter");ev(ui,type="type",text="word");idle(ui)
        expect1=raw+b"\nword";save(ui,expect1)
        key(ui,"Home",shift=True);idle(ui)
        sel=field(ui)["selection"];assert sel==[at+5,at+1],("actual new-word selection",sel,at)
        until(lambda:node(ui,"format-strike"),"strike toolbar unavailable")
        ui.tap("format-strike");idle(ui)
        expect2=raw+b"\n~~word~~";save(ui,expect2)
        ui.tap("input");key(ui,"End",cmd=True);idle(ui)
        sel=field(ui)["selection"];assert sel==[at+5,at+5],sel
        screen(ui,"actual-strike-end-before-word-delete")
        key(ui,"Backspace",ctrl=True);idle(ui);screen(ui,"actual-word-delete")
        locked=bool(node(ui,"live-pending"));record["pending_after_word_delete"]=locked
        if baseline:
            if locked:
                assert p.read_bytes()==expect2
                ui.tap("mode-preview");idle(ui);assert node(ui,"live-pending")
                ui.tap("live-discard");until(lambda:not node(ui,"live-pending"),"discard did not recover")
                ui.tap("mode-editor");idle(ui);assert p.read_bytes()==expect2
            else:record["observed_after_hash"]=sha(p.read_bytes())
            record["classification"]="pending_locked" if locked else "not_locked"
        else:
            assert not locked,"usual word delete still triggers recovery lock"
            expect3=raw+b"\n";save(ui,expect3)
            assert field(ui)["selection"]==[at+1,at+1]
            key(ui,"z",cmd=True);idle(ui);assert field(ui)["text"].endswith("word")
            assert field(ui)["selection"]==[at+5,at+5];save(ui,expect2)
            key(ui,"z",cmd=True,shift=True);idle(ui);save(ui,expect3)
            # Real typing following successful deletion, before switching.
            ev(ui,type="type",text="Q");idle(ui);save(ui,raw+b"\nQ")
            key(ui,"z",cmd=True);idle(ui);save(ui,expect3)
            ui.tap("mode-preview");until(lambda:not node(ui,"input"),"mode still blocked")
            ui.tap("mode-live");until(lambda:"Live Markdown editor" in field(ui).get("label",""),"Live re-entry blocked")
            ui.tap("mode-editor");until(lambda:field(ui).get("label")=="Markdown source","Source mode inaccessible")
            save(ui,expect3);screen(ui,"actual-source-final")
            record["classification"]="exact_word_deleted_continued_edit_undo_redo_modes"
            record["final_sha"]=sha(p.read_bytes());record["undo_redo"]=True
        observe("journey_outcome",record)
    if not baseline:
        saved=p.read_bytes()
        with Inspector(binary,out/"reopen-host",[p],watching=True,autosave=False,size=(1120,860),scale=1,theme="light")as ui:
            ui.rpc("hello",timeout=45);ui.tap("mode-editor");until(lambda:(node(ui,"input")or{}).get("label")=="Markdown source","saved document did not reopen")
            assert field(ui)["text"].encode()==saved
            screen(ui,"actual-saved-reopen");record["saved_reopen"]=True
    if fixture:assert sha(fixture.read_bytes())==original_sha
    # Verify diagnostic event contents only in local actual process logs.
    found=[]
    for log in out.rglob("nomder-app.log"):
        for line in log.read_text(errors="replace").splitlines():
            try:r=json.loads(line)
            except ValueError:continue
            if r.get("category")=="live_input" or r.get("event") in ("delete_intent","mode_guard","recovery"):
                found.append(r)
    record["scoped_diagnostic_event_count"]=len(found)
    return record

if __name__=="__main__":
    ap=argparse.ArgumentParser();ap.add_argument("binary",type=Path);ap.add_argument("out",type=Path);ap.add_argument("--helper-dir",type=Path,required=True);ap.add_argument("--fixture",type=Path);ap.add_argument("--baseline",action="store_true");ap.add_argument("--expected-version",required=True);ap.add_argument("--elf-sha",required=True)
    a=ap.parse_args()
    try:r=run(a.binary,a.helper_dir,a.out,a.fixture,a.baseline,a.expected_version,a.elf_sha)
    except Exception as ex:
        a.out.mkdir(exist_ok=True,mode=0o700)
        (a.out/"private-or-synthetic-failure.txt").write_text(traceback.format_exc())
        print("FAIL",type(ex).__name__,flush=True);raise SystemExit(1)
    (a.out/"receipt.json").write_text(json.dumps(r,indent=2,ensure_ascii=False))
    print(json.dumps(r,ensure_ascii=False),flush=True)
