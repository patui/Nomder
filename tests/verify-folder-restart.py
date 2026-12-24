#!/usr/bin/env python3
"""Root persistence at the exact visible-add boundary, titlebar exit and restart."""
import argparse,json,os,runpy,tempfile,time
from pathlib import Path
h=runpy.run_path(str(Path(__file__).with_name("verify-files-workspace.py")))
Inspector,live,node,chooser,eventually=(h[k] for k in ("Inspector","live","node","chooser","eventually"))
def run(binary,case):
    with tempfile.TemporaryDirectory(prefix="nomder-root-restart-") as d:
        t=Path(d);root=t/"项目 Root";root.mkdir();note=root/"Note.md";note.write_text("# Persistent root marker")
        state=t/"profile";state.mkdir();file=state/"folder-workspace-v1"
        with Inspector(binary,t/"first",[],watching=False,state=state,size=(1024,720),scale=1) as ui:
            ui.rpc("hello",timeout=45); eventually(lambda:live(ui,key="workspace-toggle"),"no window")
            if not live(ui,key="files-panel"):ui.tap("workspace-toggle")
            eventually(lambda:live(ui,key="files-panel"),"Files panel did not open")  # #51: starts hidden in every mode
            ui.tap("files-open-folder");eventually(lambda:chooser(ui),"no folder picker")
            ui.rpc("input",{"event":{"t":0,"type":"file-dialog","path":str(root)}})
            eventually(lambda:node(ui,root.name) and node(ui,note.name),"root was never added")
            present_at_visible=file.exists() and os.fsencode(root.resolve()) in file.read_bytes()
            if case=="kill":
                ui.proc.kill();ui.proc.wait(timeout=5)
            else:
                try:ui.tap("window-close")
                except (RuntimeError,AssertionError,BrokenPipeError,TimeoutError):pass
                assert ui.proc.wait(timeout=10)==0
            state_after=file.exists() and file.stat().st_size>32
        with Inspector(binary,t/"second",[],watching=False,state=state,size=(1024,720),scale=1) as ui:
            ui.rpc("hello",timeout=45);eventually(lambda:live(ui,key="workspace-toggle"),"no reopened window")
            initially_visible=bool(live(ui,key="files-panel"))
            if not initially_visible:ui.tap("workspace-toggle")
            eventually(lambda:live(ui,key="files-panel"),"Files panel did not open")
            try:
                eventually(lambda:node(ui,root.name) and node(ui,note.name),"root/child missing on reopen",timeout=6)
                recovered=True
            except AssertionError:
                recovered=False
            return {"case":case,"state_at_visible":present_at_visible,"state_after_exit":state_after,"workspace_initially_visible":initially_visible,"root_restored_after_toggle":recovered}
def extra(binary,baseline):
    """Real v1 migration, removal before death, visible write error and no-data-loss."""
    results={}
    with tempfile.TemporaryDirectory(prefix="nomder-root-migration-") as d:
        t=Path(d);root=t/"Existing";root.mkdir();note=root/"Note.md";original=b"# Existing root";note.write_bytes(original)
        state=t/"profile";state.mkdir();file=state/"folder-workspace-v1"
        with Inspector(baseline,t/"old",[],watching=False,state=state,size=(1024,720),scale=1)as ui:
            ui.rpc("hello",timeout=45);eventually(lambda:live(ui,key="workspace-toggle"),"no old window")
            if not live(ui,key="files-panel"):ui.tap("workspace-toggle")
            eventually(lambda:live(ui,key="files-panel"),"Files panel did not open")  # #51: starts hidden in every mode
            ui.tap("files-open-folder");eventually(lambda:chooser(ui),"old chooser missing")
            ui.rpc("input",{"event":{"t":0,"type":"file-dialog","path":str(root)}})
            eventually(lambda:node(ui,note.name),"old root not mounted")
            eventually(lambda:file.exists() and os.fsencode(root.resolve()) in file.read_bytes(),"old v1 did not persist")
            try:ui.tap("window-close")
            except (RuntimeError,AssertionError,BrokenPipeError,TimeoutError):pass
            assert ui.proc.wait(timeout=10)==0
        assert file.read_bytes().startswith(b"Nomder folder workspace v1\0")
        with Inspector(binary,t/"migrated",[],watching=False,state=state,size=(1024,720),scale=1) as ui:
            ui.rpc("hello",timeout=45);eventually(lambda:live(ui,key="workspace-toggle"),"new window absent")
            if not live(ui,key="files-panel"):ui.tap("workspace-toggle")
            eventually(lambda:live(ui,key="files-panel"),"Files panel did not open")  # #51: starts hidden in every mode
            row=eventually(lambda:node(ui,root.name),"v1 project lost in migration")
            eventually(lambda:node(ui,note.name),"v1 expansion lost")
            assert os.fsencode(root.resolve()) in file.read_bytes()
            ui.rpc("input",{"events":[dict(t=0,type="tap",button="secondary",key=row["key"])]})
            eventually(lambda:live(ui,key="files-context-remove-root"),"remove root action missing")
            ui.tap("files-context-remove-root")
            eventually(lambda:not node(ui,root.name),"root remains after detach")
            assert os.fsencode(root.resolve()) not in file.read_bytes(),"detach visible before persisted"
            ui.proc.kill();ui.proc.wait(timeout=5)
        with Inspector(binary,t/"removed",[],watching=False,state=state,size=(1024,720),scale=1) as ui:
            ui.rpc("hello",timeout=45);eventually(lambda:live(ui,key="workspace-toggle"),"no reopened window")
            if not live(ui,key="files-panel"):ui.tap("workspace-toggle")
            eventually(lambda:live(ui,key="files-panel"),"Files panel did not open")  # #51: starts hidden in every mode
            eventually(lambda:live(ui,key="files-open-folder"),"no workspace")
            assert not node(ui,root.name) and note.read_bytes()==original
        results["v1_migration_and_immediate_detach"]=True
    with tempfile.TemporaryDirectory(prefix="nomder-root-save-fail-")as d:
        t=Path(d);root=t/"Project";root.mkdir();doc=root/"Safe.md";doc.write_text("# Original bytes")
        state=t/"profile";state.mkdir();blocked=state/"folder-workspace-v1";blocked.mkdir()
        (blocked/"keep.txt").write_text("must not overwrite")
        with Inspector(binary,t/"host",[],watching=False,state=state,size=(1024,720),scale=1)as ui:
            ui.rpc("hello",timeout=45);eventually(lambda:live(ui,key="workspace-toggle"),"no window")
            if not live(ui,key="files-panel"):ui.tap("workspace-toggle")
            eventually(lambda:live(ui,key="files-panel"),"Files panel did not open")  # #51: starts hidden in every mode
            ui.tap("files-open-folder");eventually(lambda:chooser(ui),"no folder picker")
            ui.rpc("input",{"event":{"t":0,"type":"file-dialog","path":str(root)}})
            eventually(lambda:node(ui,doc.name),"root never displayed")
            err=eventually(lambda:(n:=live(ui,key="files-persistence-error")) and "Workspace not saved" in (n.get("text") or ""),"explicit save failure missing")
            assert blocked.is_dir() and (blocked/"keep.txt").read_text()=="must not overwrite" and doc.read_text()=="# Original bytes"
            # The error is independent of the asynchronous directory scan and persists
            # when a later file watcher/fallback tick refreshes the tree.
            (root/"New.md").write_text("# New external file")
            eventually(lambda:node(ui,"New.md"),"fallback did not refresh")
            assert live(ui,key="files-persistence-error")
            logs=list((state/"logs").glob("*.log"));eventually(lambda:any("WorkspaceSaveFailed" in f.read_text() for f in logs),"workspace diagnostic missing")
            assert all(str(root) not in f.read_text() for f in logs),"path leaked into diagnostics"
        results["write_failure_visible_and_original_preserved"]=True
    return results
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);p.add_argument("--green",action="store_true");p.add_argument("--baseline",type=Path);p.add_argument("--extras-only",action="store_true");a=p.parse_args()
    results=[] if a.extras_only else [run(a.binary.resolve(),case) for case in ("close","kill","kill","kill")]
    if a.green:assert all(x["state_at_visible"] and x["state_after_exit"] and x["root_restored_after_toggle"] and x["workspace_initially_visible"] for x in results),results
    if a.baseline:results.append(extra(a.binary.resolve(),a.baseline.resolve()))
    a.out.write_text(json.dumps(results,indent=2)+"\n");print(json.dumps(results,indent=2))
