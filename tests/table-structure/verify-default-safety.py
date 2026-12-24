#!/usr/bin/env python3
"""Actual default table editing: disk safety, durable recovery, and size gates."""
import argparse, json, os, runpy, time
from pathlib import Path

HERE=Path(__file__).resolve().parent
h=runpy.run_path(str(HERE/"verify-source-menu.py"))
Inspector,wait,node,event,source_is,shortcut,open_from_cell=(h[k] for k in ("Inspector","wait","node","event","source_is","shortcut","open_from_cell"))
BEFORE,AFTER,BOM=(h[k] for k in ("BEFORE","AFTER_ROW","BOM"))
conf=runpy.run_path(str(HERE.parent/"verify-conflict-actions.py"))
write_disk,journal_snapshots=conf["write_disk"],conf["journal_snapshots"]
EXTERNAL=BEFORE.replace("first","other")
LATEST=BEFORE.replace("first","third")
assert len(EXTERNAL)==len(BEFORE)==len(LATEST)

def data(s):return BOM+s.encode()
def start(ui):
    ui.rpc("hello",timeout=45);ui.wait("Component",seconds=20)
    event(ui,type="tap",key="mode-split")
    wait(lambda:source_is(ui,BEFORE),"table Source absent")
    ui.tap("input");open_from_cell(ui,2)
    wait(lambda:(n:=node(ui,"table-move-row-down")) and not n.get("disabled"),"enabled row command missing")
def move(ui):
    event(ui,type="tap",key="table-move-row-down")
    wait(lambda:source_is(ui,AFTER),"table edit absent")
def manual(binary,root):
    root.mkdir();doc=root/"Manual.md";doc.write_bytes(data(BEFORE))
    with Inspector(binary,root/"host",[doc],watching=True,autosave=False,size=(1020,780)) as ui:
        start(ui);move(ui);assert doc.read_bytes()==data(BEFORE)
        write_disk(doc,data(EXTERNAL))
        wait(lambda:any("File changed on disk" in (n.get("text") or n.get("label") or "") for n in ui.tree()),"external conflict not visible")
        assert source_is(ui,AFTER)
        ui.tap("input");open_from_cell(ui,2)
        wait(lambda:(n:=node(ui,"format-notice")) and "Resolve" in (n.get("text") or n.get("label") or ""),"structure edit not refused during conflict")
        assert not node(ui,"table-move-row-down")
        write_disk(doc,data(LATEST))
        shortcut(ui,"s",cmd=True,ctrl=True)
        assert doc.read_bytes()==data(LATEST) and source_is(ui,AFTER)
    return "same-size external replacement and late Save kept disk and local table"

def saved(binary,root):
    root.mkdir();doc=root/"Saved.md";doc.write_bytes(data(BEFORE));state=root/"state"
    with Inspector(binary,root/"host",[doc],watching=True,autosave=True,state=state,size=(1020,780)) as ui:
        start(ui);move(ui)
        wait(lambda:doc.read_bytes()==data(AFTER),"table edit not autosaved",timeout=12)
        assert source_is(ui,AFTER)
        ui.rpc("wait",{"idle":True,"timeout":10},timeout=15)
        ui.proc.kill();ui.proc.wait(timeout=5)
    with Inspector(binary,root/"restart",[doc],watching=True,autosave=True,state=state,size=(1020,780)) as ui:
        ui.rpc("hello",timeout=45);ui.wait("Bravo",seconds=20)
        assert doc.read_bytes()==data(AFTER)
        event(ui,type="tap",key="mode-editor");wait(lambda:source_is(ui,AFTER),"saved table did not return")
        tab=next(n for n in ui.tree() if n.get("role")=="tab" and n.get("label")==doc.name)
        ui.rpc("input",{"events":[dict(t=0,type="tap",button="secondary",key=tab["key"])]})
        wait(lambda:node(ui,"tab-local-history"),"table history entry absent")
        ui.tap("tab-local-history")
        wait(lambda:node(ui,"history-sidebar") and any("Original on disk" in (n.get("text") or "") for n in ui.tree()),"table original not in local history")
        wait(lambda:node(ui,"history-native-diff"),"table diff absent")
        assert doc.read_bytes()==data(AFTER)
        ui.tap("history-back");wait(lambda:source_is(ui,AFTER),"table editor not restored from history")
        assert doc.read_bytes()==data(AFTER)
    return "autosaved BOM/CRLF table recovered after process kill and original available in history"

def conflicted(binary,root):
    root.mkdir();doc=root/"Crash.md";doc.write_bytes(data(BEFORE));state=root/"state"
    with Inspector(binary,root/"host",[doc],watching=True,autosave=True,state=state,size=(1020,780)) as ui:
        start(ui)
        # The structure edit returns in an actual presented frame. Immediately replace
        # the source before the 850ms autosave deadline; assert the baseline was not written.
        event(ui,type="tap",key="table-move-row-down")
        assert doc.read_bytes()==data(BEFORE),"autosave deadline elapsed before the external write"
        write_disk(doc,data(EXTERNAL))
        wait(lambda:source_is(ui,AFTER),"local table edit disappeared")
        def detached():
            assert doc.read_bytes()==data(EXTERNAL),"autosave overwrote the external bytes"
            for bom,caret,path,title,baseline,content in journal_snapshots(state):
                if not path and not baseline and content==AFTER.encode() and b"Crash.md" in title:
                    assert bom==1 and caret>0
                    return True
        wait(detached,"no durable detached table conflict checkpoint",timeout=15)
        ui.proc.kill();ui.proc.wait(timeout=5)
    with Inspector(binary,root/"restart",[doc],watching=True,autosave=True,state=state,size=(1020,780)) as ui:
        ui.rpc("hello",timeout=45)
        label="Recovered – Conflict – Crash.md"
        ui.wait(label,seconds=20)
        tab=next(n for n in ui.tree() if n.get("role")=="tab" and n.get("label")==label)
        ui.tap(tab["key"]);wait(lambda:source_is(ui,AFTER),"local table not recovered after SIGKILL")
        assert doc.read_bytes()==data(EXTERNAL)
    return "autosave conflict kept external bytes and recovered exact detached table"

def navigation(binary,root):
    root.mkdir();doc=root/"Navigate.md"
    source="# Intro\r\n\r\n"+BEFORE+"\r\n\r\n# After table\r\n\r\nTail"
    changed=source.replace(BEFORE,AFTER);doc.write_bytes(data(source))
    with Inspector(binary,root/"host",[doc],watching=False,autosave=False,size=(1440,900)) as ui:
        ui.rpc("hello",timeout=45);ui.wait("Component",seconds=20)
        event(ui,type="tap",key="mode-split");wait(lambda:source_is(ui,source),"Source not visible")
        ui.tap("input");open_from_cell(ui,4)
        wait(lambda:(n:=node(ui,"table-move-row-down")) and not n.get("disabled"),"enabled move absent")
        event(ui,type="tap",key="table-move-row-down");wait(lambda:source_is(ui,changed),"table row order not changed")
        wait(lambda:any(n.get("role")=="table" for n in ui.tree()),"table preview absent")
        shortcut(ui,"f",cmd=True,ctrl=True);wait(lambda:node(ui,"find"),"Find bar absent")
        ui.tap("find");event(ui,type="type",text="Bravo")
        wait(lambda:(n:=node(ui,"find-count")) and n.get("text")=="1","Find did not locate one moved table cell")
        ui.tap("close-find")
        ui.tap("outline-direct")
        wait(lambda:any((n.get("key") or "").startswith("toc-") and "After table" in (n.get("label") or n.get("text") or "") for n in ui.tree()),"Outline tail missing")
        row=next(n for n in ui.tree() if (n.get("key") or "").startswith("toc-") and "After table" in (n.get("label") or n.get("text") or ""))
        ui.tap(row["key"]);ui.rpc("wait",{"idle":True,"timeout":12},timeout=16)
        wait(lambda:any(n.get("role")=="heading" and n.get("text")=="After table" for n in ui.tree()),"tail heading not rendered")
        assert source_is(ui,changed) and doc.read_bytes()==data(source)
    return "Find and Outline use new table source, original remains unchanged"

def boundaries(binary,root):
    root.mkdir();doc=root/"Oversize.md";source=BEFORE+"\n\n"+("bounded extra line\n"*30000);doc.write_bytes(data(source))
    assert len(doc.read_bytes())>512*1024
    with Inspector(binary,root/"editor",[doc],watching=False,autosave=False,size=(1020,780),duration=160) as ui:
        ui.rpc("hello",timeout=45);ui.wait("Component",seconds=30)
        event(ui,type="tap",key="mode-editor")
        wait(lambda:node(ui,"markdown-format-toolbar") and node(ui,"input"),"ordinary editor did not mount",timeout=90)
        # The Table entry and Shift+F10 are hidden for now (#42).
        shortcut(ui,"F10",shift=True)
        ui.rpc("wait",{"idle":True,"timeout":12},timeout=16)
        assert not node(ui,"table-actions-trigger"),"hidden Table entry is rendered"
        assert not node(ui,"table-move-row-down") and doc.read_bytes()==data(source)
    big=root/"Read-only.md";big.write_text(BEFORE+"\n\n"+("read only paragraph with bounded words\n"*470000))
    assert big.stat().st_size>16*1024*1024
    original=big.stat().st_size
    for continuous in ("0","1"):
        previous=os.environ.get("NOMDER_CONTINUOUS_PREVIEW")
        os.environ["NOMDER_CONTINUOUS_PREVIEW"]=continuous
        try:
            with Inspector(binary,root/("readonly-"+continuous),[big],watching=False,autosave=False,size=(1020,780),duration=120) as ui:
                ui.rpc("hello",timeout=45);ui.wait("Component",seconds=35)
                assert not node(ui,"table-actions-trigger") and not node(ui,"markdown-format-toolbar")
                assert big.stat().st_size==original
        finally:
            if previous is None:os.environ.pop("NOMDER_CONTINUOUS_PREVIEW",None)
            else:os.environ["NOMDER_CONTINUOUS_PREVIEW"]=previous
    return "512KiB refusal and >16MiB paged/continuous no edit controls"

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("binary",type=Path);p.add_argument("--output",required=True,type=Path);p.add_argument("--case",choices=("manual","saved","conflicted","boundaries","navigation","all"),default="all")
    a=p.parse_args();a.output.mkdir(parents=True,exist_ok=True);result={}
    for f in (manual,saved,conflicted,navigation,boundaries):
        if a.case not in ("all",f.__name__):continue
        result[f.__name__]=f(a.binary.resolve(),a.output/f.__name__);print(f.__name__,result[f.__name__],flush=True)
    (a.output/("result-"+a.case+".json")).write_text(json.dumps(result,indent=2)+"\n")
