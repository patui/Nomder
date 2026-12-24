#!/usr/bin/env python3
"""Actual local multi-root workspace and safe import, including restart."""
import argparse,hashlib,json,pathlib,runpy,shutil,tempfile,time
P=pathlib.Path
h=runpy.run_path(str(P(__file__).with_name("verify-files-workspace.py")))
Inspector,live,node,chooser,eventually,tabs=(h[k] for k in ("Inspector","live","node","chooser","eventually","tabs"))
def tap(ui,key):
    eventually(lambda:live(ui,key=key),"missing "+key)
    ui.rpc("input",{"events":[dict(t=0,type="tap",key=key)]},timeout=30)
def context(ui,key):
    ui.rpc("input",{"events":[dict(t=0,type="tap",button="secondary",key=key)]},timeout=30)
    eventually(lambda:live(ui,key="files-context-copy-path"),"file tree context did not appear")
def replace(ui,key,text):
    tap(ui,key);ui.rpc("input",{"events":[dict(t=0,type="key",name="a",cmd=True),dict(t=.03,type="type",text=text)]})
def folder(ui,path):
    eventually(lambda:live(ui,key="files-more"),"Files panel missing")
    if not live(ui,key="files-open-folder"):
        tap(ui,"files-more");eventually(lambda:live(ui,key="workspace-add-folder"),"Files header menu missing")
        tap(ui,"workspace-add-folder")
    else:
        tap(ui,"files-open-folder")
    eventually(lambda:(d:=chooser(ui)) and d.get("kind")=="folder","workspace directory dialog missing")
    ui.rpc("input",{"event":{"t":0,"type":"file-dialog","path":str(path)}})
    return eventually(lambda:node(ui,path.name),"root did not appear")
def expand(ui,name):
    row=eventually(lambda:node(ui,name),"missing branch "+name)
    if not row.get("expanded"):tap(ui,row["key"])
    return eventually(lambda:(r:=node(ui,name)) and r.get("expanded") and r,"branch did not expand")
def real_tabs(ui):
    return sorted(n["key"] for n in ui.tree() if n.get("role")=="tab" and n.get("label")!="Welcome.md")
def roots(ui,names):
    return [x.get("label") for x in sorted((n for n in ui.tree() if n.get("role")=="treeitem" and n.get("label") in names),key=lambda n:n["rect"][1])]
def exit_app(ui):
    tap(ui,"more");eventually(lambda:live(ui,key="exit"),"Exit not shown")
    try:tap(ui,"exit")
    except(RuntimeError,BrokenPipeError,AssertionError):
        if ui.proc.poll() not in (0,None):raise
    assert ui.proc.wait(timeout=15)==0
def save(ui,out,name):
    ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
    p=ui.folder/(name+".png");ui.rpc("snap",{"path":str(p)},timeout=30)
    shutil.copyfile(p,out/p.name);return hashlib.sha256(p.read_bytes()).hexdigest()
def run(binary,out,native,red):
    with tempfile.TemporaryDirectory(prefix="nomder-multi-root-real-")as tmp:
        t=P(tmp);state=t/"profile";state.mkdir();a=t/"Project A";b=t/"Imported notes";outside=t/"External";
        (a/"Guides"/"Deep").mkdir(parents=True);(b/"Reports").mkdir(parents=True);outside.mkdir()
        first=a/"Architecture.md";first.write_text("# Architecture\n\nLocal sources.\n")
        deep=a/"Guides"/"Deep"/"Nested.md";deep.write_text("# Nested file\n")
        second=b/"Reports"/"Status.md";second.write_text("# Current status\n")
        imported=outside/"Imported.md";payload=b"\xef\xbb\xbf# Imported\r\n"+("甲"*25000).encode()+b"\r\n";imported.write_bytes(payload)
        duplicate=outside/"Status.md";duplicate.write_text("must not overwrite project")
        invalid=outside/"Broken.md";invalid.write_bytes(b"\xff\xfe")
        with Inspector(binary,t/"host",[first],watching=native,size=(1440,900),scale=1,state=state)as ui:
            ui.rpc("hello",timeout=45);ui.wait("Architecture",seconds=15)
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            tap(ui,"workspace-toggle")
            root_a=folder(ui,a);key_a=root_a["key"]
            root_b=folder(ui,b);key_b=root_b["key"]
            if red:
                assert not node(ui,a.name) and node(ui,b.name),"old single-root replacement was not reproduced"
                return {"old_single_root_replaces":True}
            assert roots(ui,(a.name,b.name))==[a.name,b.name] and node(ui,a.name)["key"]==key_a
            expand(ui,"Guides");expand(ui,"Deep")
            eventually(lambda:node(ui,"Nested.md"),"lazy nested branch absent")
            expand(ui,"Reports");eventually(lambda:node(ui,"Status.md"),"second root branch absent")
            folder(ui,a);eventually(lambda:(n:=live(ui,key="files-notice")) and "already in the workspace" in (n.get("text") or ""),"duplicate root not explicitly recognized")
            assert roots(ui,(a.name,b.name))==[a.name,b.name]
            assert node(ui,a.name)["key"]==key_a and node(ui,b.name)["key"]==key_b
            assert node(ui,"Deep").get("expanded") is True
            (a/"Guides"/"Deep"/"A added.md").write_text("# A external")
            (b/"Reports"/"B added.md").write_text("# B external")
            eventually(lambda:node(ui,"A added.md") and node(ui,"B added.md"),"two root watches did not refresh",timeout=12)
            # Select Reports as the explicit import destination; no moving originals.
            tap(ui,node(ui,"Reports")["key"])
            tap(ui,"files-more");eventually(lambda:live(ui,key="files-import"),"Import missing from Files header menu")
            tap(ui,"files-import")
            eventually(lambda:(n:=live(ui,key="files-import-choose")) and not n.get("disabled",False),"import preparation not ready")
            tap(ui,"files-import-choose")
            eventually(lambda:chooser(ui),"file import chooser missing")
            ui.rpc("input",{"event":{"t":0,"type":"file-dialog","paths":[str(imported),str(duplicate),str(invalid)]}})
            dest=b/"Reports"/imported.name
            eventually(lambda:dest.exists() and not live(ui,key="files-import-choose"),"import did not complete",timeout=15)
            assert dest.read_bytes()==payload and imported.read_bytes()==payload
            assert second.read_text()=="# Current status\n" and not (b/"Reports"/invalid.name).exists()
            eventually(lambda:node(ui,imported.name),"imported file row missing")
            eventually(lambda:(n:=live(ui,key="files-action-message")) and "Imported 1 file(s). 2 not imported." in (n.get("text") or ""),"partial import report not visible")
            tap(ui,"files-action-dismiss")
            # Folder-specific context must target B, not the active A document.
            context(ui,node(ui,"Reports")["key"])
            tap(ui,"files-context-new-folder")
            eventually(lambda:live(ui,key="files-create-name"),"root-specific folder create not prepared")
            replace(ui,"files-create-name","Context folder");tap(ui,"files-create-submit")
            eventually(lambda:(b/"Reports"/"Context folder").is_dir() and node(ui,"Context folder"),"folder context created in the wrong project")
            assert not (a/"Context folder").exists()
            context(ui,node(ui,"Context folder")["key"]);tap(ui,"files-context-new-markdown")
            eventually(lambda:live(ui,key="files-create-name"),"new Markdown context not prepared")
            replace(ui,"files-create-name","Context note");tap(ui,"files-create-submit")
            created=b/"Reports"/"Context folder"/"Context note.md"
            eventually(lambda:created.is_file() and live(ui,label=created.name,role="tab"),"new file not opened in selected project")
            assert created.read_bytes()==b"" and not (a/"Context note.md").exists()
            # File context Rename goes through the existing verified document transaction.
            context(ui,node(ui,"B added.md")["key"]);tap(ui,"files-context-rename")
            eventually(lambda:live(ui,key="rename-filename"),"file tree rename unavailable")
            replace(ui,"rename-filename","B renamed.md");tap(ui,"rename-apply")
            eventually(lambda:(b/"Reports"/"B renamed.md").exists() and not (b/"Reports"/"B added.md").exists(),"rename not committed")
            eventually(lambda:node(ui,"B renamed.md"),"renamed tree row missing")
            # Trash is explicit and cancellable; do not trash any user paths.
            context(ui,node(ui,"A added.md")["key"]);tap(ui,"files-context-trash")
            eventually(lambda:live(ui,key="files-trash-apply"),"Trash confirmation missing")
            tap(ui,"files-trash-cancel");assert (a/"Guides"/"Deep"/"A added.md").exists()
            assert not any(x.name.startswith(".nomder-import-") for x in (b/"Reports").iterdir())
            # Keep document source and tab identity; choose both roots' nested expanded states.
            tabset=real_tabs(ui)
            assert first.read_text()=="# Architecture\n\nLocal sources.\n"
            frame=save(ui,out,("native" if native else "poll")+"-multi-root")
            eventually(lambda:(state/"folder-workspace-v1").exists(),"workspace snapshot not persisted")
            exit_app(ui)
        with Inspector(binary,t/"restart",[],watching=native,size=(1440,900),scale=1,state=state)as ui:
            ui.rpc("hello",timeout=45);eventually(lambda:live(ui,label="B renamed.md",role="tab"),"renamed file tab not restored")
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            if not live(ui,key="files-panel"):tap(ui,"workspace-toggle")
            eventually(lambda:roots(ui,(a.name,b.name))==[a.name,b.name] and node(ui,"Nested.md") and node(ui,imported.name),"root order or nested expansion not restored",timeout=20)
            assert real_tabs(ui)==tabset, (real_tabs(ui),tabset)
            # Remove only the second project, while its original and imported files remain.
            context(ui,node(ui,b.name)["key"]);tap(ui,"files-context-remove-root")
            eventually(lambda:not node(ui,b.name) and node(ui,a.name),"root removal failed")
            assert dest.read_bytes()==payload and imported.read_bytes()==payload and second.is_file()
            assert real_tabs(ui)==tabset
            exit_app(ui)
        with Inspector(binary,t/"restart-after-remove",[],watching=native,size=(1440,900),scale=1,state=state)as ui:
            ui.rpc("hello",timeout=45)
            if not live(ui,key="files-panel"):tap(ui,"workspace-toggle")
            eventually(lambda:node(ui,a.name),"remaining root not restored")
            assert not node(ui,b.name) and dest.exists()
        return {"native_enabled":native,"two_roots_ordered":True,"nested_restored":True,"source_import_sha256":hashlib.sha256(payload).hexdigest(),
                "invalid_and_duplicate_preserved":True,"removed_root_not_deleted":True,"context_create_rename_trash_cancel":True,"screenshot_sha256":frame}
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--binary",type=P,required=True);p.add_argument("--out",type=P,required=True);p.add_argument("--red",action="store_true");a=p.parse_args();a.out.mkdir(parents=True)
    r=[run(a.binary.resolve(),a.out,True,a.red)]
    if not a.red:r.append(run(a.binary.resolve(),a.out,False,False))
    (a.out/"checks.json").write_text(json.dumps(r,indent=2)+"\n");print(json.dumps(r,indent=2))
