#!/usr/bin/env python3
"""Real software-Vulkan Files UI gate: focus mode, native/fallback tree refresh, safe creation."""
import argparse, hashlib, json, pathlib, runpy, shutil, tempfile, time
P=pathlib.Path
h=runpy.run_path(str(P(__file__).with_name("verify-files-workspace.py")))
Inspector,live,node,tabs,chooser,eventually=(h[k] for k in ("Inspector","live","node","tabs","chooser","eventually"))
choose_dark=h["choose_dark"]

def tap(ui,k):eventually(lambda:live(ui,key=k),f"missing {k}"); ui.tap(k)
def key(ui,key,**mods):ui.rpc("input",{"events":[dict(t=0,type="key",name=key,**mods)]})
def replace(ui,k,text):
    tap(ui,k);key(ui,"a",cmd=True)
    if text:ui.rpc("input",{"events":[dict(t=0,type="type",text=text)]})
    else:key(ui,"Backspace")
def shot(ui,out,name):
    ui.rpc("wait",{"idle":True,"timeout":12},timeout=16)
    path=ui.folder/(name+".png");ui.rpc("snap",{"path":str(path)})
    shutil.copyfile(path,out/path.name)
    return hashlib.sha256(path.read_bytes()).hexdigest()
def select_folder(ui,root):
    eventually(lambda:live(ui,key="files-more"),"Files panel missing")
    if not live(ui,key="files-open-folder"):
        tap(ui,"files-more");eventually(lambda:live(ui,key="workspace-add-folder"),"Files header menu missing")
        tap(ui,"workspace-add-folder")
    else:
        tap(ui,"files-open-folder")
    eventually(lambda:(d:=chooser(ui)) and d.get("kind")=="folder","folder chooser missing")
    ui.rpc("input",{"event":{"t":0,"type":"file-dialog","path":str(root)}})
    return eventually(lambda:node(ui,root.name),"root missing")
def open_create(ui,dir):
    tap(ui,"files-new-folder" if dir else "files-new-markdown")
    eventually(lambda:(n:=live(ui,key="files-create-submit")) and not n.get("disabled",False) and live(ui,key="files-create-name"),"create dialog not ready")
def create(ui,dir,name):
    open_create(ui,dir);replace(ui,"files-create-name",name);tap(ui,"files-create-submit")
def run(binary,out,native,red=False):
    with tempfile.TemporaryDirectory(prefix="nomder-real-files-management-") as tmp:
        tmp=P(tmp);root=tmp/"Project";root.mkdir();docs=root/"Guides";docs.mkdir()
        src=root/"Architecture.md";body="# Architecture overview\n\n"+"\n\n".join(f"## Section {i:02d}\n\nSame document, local-first rendering and version history." for i in range(60))+"\n"
        src.write_text(body);(docs/"Original.md").write_text("original")
        with Inspector(binary,tmp/"app",[src],watching=native,size=(1280,800),scale=1,theme="dark" if not native else None) as ui:
            ui.rpc("hello",timeout=45);ui.wait("Architecture overview",seconds=15)
            if not native and not red: choose_dark(ui)
            before=tabs(ui);doc=next(n for n in ui.tree() if n.get("role")=="tab" and n.get("label")==src.name)["key"].removeprefix("select-")
            if red:
                assert live(ui,key="workspace-activity-rail") and not live(ui,key="workspace-toggle")
                tap(ui,"rail-files");select_folder(ui,root)
                (root/"Added.md").write_text("outside app")
                time.sleep(2.5);assert not node(ui,"Added.md") and not live(ui,key="files-new-markdown")
                return {"old_ui_always_rail":True,"old_no_external_refresh":True}
            assert not live(ui,key="workspace-activity-rail") and not live(ui,key="files-panel")
            toggle=eventually(lambda:live(ui,key="workspace-toggle"),"titlebar toggle missing")["rect"]
            assert toggle[0]<40 and toggle[1]<35,toggle
            preview=eventually(lambda:live(ui,key=f"scroll-{doc}"),"preview viewport missing")["rect"]
            assert preview[0]<2 and preview[2]>=1275,preview
            bar=live(ui,key="workspace-top-bar")["rect"];assert bar[0]<2 and bar[2]>=1275,bar
            first=shot(ui,out,("native" if native else "poll")+"-focused")
            if not native:
                from PIL import Image
                with Image.open(out/"poll-focused.png") as im:
                    assert max(im.convert("RGB").getpixel((1250,760)))<100,"dark theme not actually rendered"
            x,y,w,h=preview
            ui.rpc("input",{"events":[dict(t=0,type="wheel",x=x+w/2,y=y+h/2,dy=-850,precise=True)]})
            def shown_sections():
                port=live(ui,key=f"scroll-{doc}")["rect"];_,top,_,height=port
                return {n.get("text") for n in ui.tree() if (n.get("text") or "").startswith("Section ")
                        and top+8<n["rect"][1]<top+height-35}
            anchor=eventually(lambda:(names:=shown_sections()) and "Section 00" not in names and names,"wheel did not move away from first section")

            tap(ui,"workspace-toggle")
            root_row=select_folder(ui,root);rootid=root_row["key"]
            assert root_row.get("expanded") is True and live(ui,key="files-tree-frame")
            guide=eventually(lambda:node(ui,"Guides"),"nested folder missing")
            gid=guide["key"];ui.tap(gid)
            original=eventually(lambda:node(ui,"Original.md"),"nested lazy read missing")["key"]
            assert not live(ui,key="workspace-activity-rail")
            expanded=eventually(lambda:live(ui,key=f"scroll-{doc}"),"expanded preview missing")["rect"]
            assert expanded[0]>146 and expanded[2]<preview[2],expanded
            panel=live(ui,key="workspace-sidebar")["rect"];bar=live(ui,key="workspace-top-bar")["rect"]
            assert abs(panel[1]-bar[1])<=1 and abs(panel[0]+panel[2]+1-bar[0])<=2,(panel,bar)
            assert bar[0]>146 and bar[2]<1275 and abs(expanded[0]-bar[0])<=2,(bar,expanded)
            eventually(lambda:bool(anchor & shown_sections()),"expanding Files lost the reading anchor")
            added=root/"Added.md";added.write_text("external add")
            eventually(lambda:node(ui,"Added.md"),"external file add not refreshed",timeout=10)
            (docs/"Original.md").rename(docs/"Renamed.md")
            eventually(lambda:node(ui,"Renamed.md") and not node(ui,"Original.md"),"nested external rename not refreshed",timeout=10)
            assert node(ui,"Guides")["key"]==gid and node(ui,"Guides").get("expanded") is True
            (docs/"Renamed.md").unlink();eventually(lambda:not node(ui,"Renamed.md"),"external deletion not refreshed",timeout=10)
            assert tabs(ui)==before and src.read_text()==body
            second=shot(ui,out,("native" if native else "poll")+"-expanded")
            tap(ui,"workspace-toggle");eventually(lambda:not live(ui,key="files-panel"),"toggle did not hide panel")
            eventually(lambda:(n:=live(ui,key=f"scroll-{doc}")) and n["rect"][2]>=1275,"focused viewport did not regain full width")
            assert tabs(ui)==before
            eventually(lambda:(n:=live(ui,key="workspace-top-bar")) and n["rect"][0]<2 and n["rect"][2]>=1275,"tabs did not reclaim width")
            eventually(lambda:bool(anchor & shown_sections()),"collapsing Files lost the reading anchor")
            tap(ui,"workspace-toggle");eventually(lambda:node(ui,"Guides"),"tree lost after toggle")
            assert node(ui,"Guides")["key"]==gid and node(ui,"Guides").get("expanded") is True
            # Select root (toggle its disclosure intentionally), then safe create.
            ui.tap(rootid)
            open_create(ui,False);replace(ui,"files-create-name","cancelled");tap(ui,"files-create-cancel")
            eventually(lambda:not live(ui,key="files-create-name"),"Cancel did not close")
            assert not (root/"cancelled.md").exists()
            create(ui,False,"../escape")
            eventually(lambda:live(ui,key="files-create-error"),"invalid basename not rejected")
            assert not (tmp/"escape.md").exists()
            replace(ui,"files-create-name",src.name);tap(ui,"files-create-submit")
            eventually(lambda:(n:=live(ui,key="files-create-error")) and "Could not create" in (n.get("text") or ""), "same name not rejected")
            assert src.read_text()==body
            tap(ui,"files-create-cancel")
            create(ui,True,"New folder")
            eventually(lambda:(root/"New folder").is_dir() and node(ui,"New folder"),"new folder not visible",timeout=10)
            assert tabs(ui)==before
            new=node(ui,"New folder");ui.tap(new["key"])
            create(ui,False,"New note")
            target=root/"New folder"/"New note.md"
            eventually(lambda:target.is_file() and any(n.get("label")==target.name and n.get("role")=="tab" for n in ui.tree()),"created markdown not opened",timeout=10)
            assert target.read_bytes()==b"" and src.read_text()==body
            assert live(ui,key="input"),"created Markdown should open in Source mode"
            assert len(tabs(ui))==len(before)+1
            return {"native_enabled":native,"source_sha256":hashlib.sha256(src.read_bytes()).hexdigest(),"stable_folder_id":gid,
                    "full_preview_width":preview[2],"expanded_width":expanded[2],"focus_frame":first,"expanded_frame":second,
                    "external_add_rename_delete":True,"create_and_cancel_collision":True}
if __name__=="__main__":
    a=argparse.ArgumentParser();a.add_argument("--binary",type=P,required=True);a.add_argument("--out",type=P,required=True);a.add_argument("--red",action="store_true")
    a=a.parse_args();a.out.mkdir(parents=True);r=[run(a.binary.resolve(),a.out,True,a.red)]
    if not a.red:r.append(run(a.binary.resolve(),a.out,False))
    (a.out/"checks.json").write_text(json.dumps(r,indent=2)+"\n");print(json.dumps(r,indent=2))
