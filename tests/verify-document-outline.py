#!/usr/bin/env python3
"""Actual document-edge collapsed/expanded Outline, geometry, navigation and history route."""
import argparse,hashlib,json,runpy,shutil,tempfile
from pathlib import Path
h=runpy.run_path(str(Path(__file__).with_name("verify-files-workspace.py")))
Inspector,live,node,chooser,eventually,choose_dark,tabs=(h[k] for k in ("Inspector","live","node","chooser","eventually","choose_dark","tabs"))
def snap(ui,out,name):
    ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
    src=ui.folder/(name+".png");ui.rpc("snap",{"path":str(src)},timeout=30);dest=out/src.name;shutil.copyfile(src,dest)
    return hashlib.sha256(dest.read_bytes()).hexdigest()
def geometry(ui,key):return eventually(lambda:live(ui,key=key),"no "+key)["rect"]
def active_tab(ui,name):return eventually(lambda:live(ui,label=name,role="tab"),"no active tab")["key"]
def run(binary,out,theme,width):
    with tempfile.TemporaryDirectory(prefix="nomder-document-outline-")as d:
        t=Path(d);root=t/"Project";root.mkdir()
        body="# Architecture overview\n\nNative Markdown with a focused outline.\n\n"
        for i,title in enumerate(("Core principles","Rendering pipeline","Storage and history","Release notes","Testing and acceptance")):
            body+="## "+title+"\n\n"+("Natural technical text to make scrolling and reflow meaningful. "*10+"\n\n")*5
            body+="### Section "+str(i+1)+"\n\n"+("Further details about the implementation. "*9+"\n\n")*3
        doc=root/"Architecture.md";doc.write_text(body);(root/"Guide.md").write_text("# Guide")
        with Inspector(binary,t/"run",[doc],watching=False,size=(width,820),scale=1,theme=theme)as ui:
            ui.rpc("hello",timeout=45);ui.wait("Architecture overview",seconds=15)
            if theme=="dark":choose_dark(ui)
            tab=active_tab(ui,doc.name);ident=tab.removeprefix("select-");original_tabs=tabs(ui)
            key="scroll-"+ident;panel="outline-panel-"+ident;trigger="outline-direct"
            viewport=geometry(ui,key);button=geometry(ui,trigger);topbar=geometry(ui,"workspace-top-bar")
            assert not live(ui,key=panel) and not live(ui,key="mode-history"),"unexpected persistent old routes"
            # #185: the collapsed toggle sits at the top-right, inset clear of the scrollbar.
            assert viewport[0]+viewport[2]-48<=button[0]+button[2]<=viewport[0]+viewport[2]-8 and button[1]>=topbar[1]+topbar[3],(button,viewport,topbar)
            collapsed=snap(ui,out,f"{theme}-{width}-collapsed")
            ui.tap(trigger)
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            outline=geometry(ui,panel);reading=geometry(ui,key)
            assert reading[0]+reading[2]<=outline[0]+1 and outline[0]+outline[2]<=viewport[0]+viewport[2]+1 and reading[2]<viewport[2],(outline,reading,viewport)
            expanded=snap(ui,out,f"{theme}-{width}-expanded")
            # Go to a real distant heading, not just its outline entry.
            ui.tap("toc-"+ident+"-7")
            expected=eventually(lambda:live(ui,key="heading-"+ident+"-7"),"heading navigation failed")
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20);r=geometry(ui,key);y=geometry(ui,"heading-"+ident+"-7")[1]
            assert r[1]-2<=y<=r[1]+r[3],(r,y)
            ui.rpc("input",{"events":[dict(t=0,type="move",x=width-20,y=800)]})
            selected=snap(ui,out,f"{theme}-{width}-selected")
            from PIL import Image
            active_row=geometry(ui,"toc-"+ident+"-7")
            with Image.open(out/f"{theme}-{width}-selected.png") as im:
                actual=im.convert("RGB").getpixel((int(active_row[0]+active_row[2]-8),int(active_row[1]+active_row[3]/2)))
                wanted=(230,236,248) if theme=="light" else (46,56,72)
                assert all(abs(a-b)<=2 for a,b in zip(actual,wanted)),("clicked chapter not highlighted",actual,wanted,active_row)
            ui.tap(trigger)
            restored=eventually(lambda:(r:=live(ui,key=key)) and not live(ui,key=panel) and abs(r["rect"][2]-viewport[2])<=2 and r["rect"],"collapse did not restore viewport width",timeout=8)
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            restored=geometry(ui,key);y=geometry(ui,"heading-"+ident+"-7")[1]
            assert restored[1]-2<=y<=restored[1]+restored[3],("collapse lost heading anchor",y,restored)
            # Reopen after scrolling while closed: the marker must not retain a stale chapter.
            r=geometry(ui,key)
            ui.rpc("input",{"events":[dict(t=0,type="wheel",x=r[0]+r[2]/2,y=r[1]+r[3]/2,dy=20000,precise=True)]})
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            ui.tap(trigger);ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            first=geometry(ui,"toc-"+ident+"-0")
            snap(ui,out,f"{theme}-{width}-reopen-highlight")
            with Image.open(out/f"{theme}-{width}-reopen-highlight.png") as im:
                actual=im.convert("RGB").getpixel((int(first[0]+first[2]-8),int(first[1]+first[3]/2)))
                assert all(abs(a-b)<=2 for a,b in zip(actual,wanted)),("reopening after closed scroll left stale chapter",actual,wanted)
            # Re-select the distant chapter, then scroll while the outline is open.
            ui.tap("toc-"+ident+"-7");ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            r=geometry(ui,key)
            ui.rpc("input",{"events":[dict(t=0,type="wheel",x=r[0]+r[2]/2,y=r[1]+r[3]/2,dy=20000,precise=True)]})
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            first=geometry(ui,"toc-"+ident+"-0")
            followed=snap(ui,out,f"{theme}-{width}-scroll-highlight")
            with Image.open(out/f"{theme}-{width}-scroll-highlight.png") as im:
                actual=im.convert("RGB").getpixel((int(first[0]+first[2]-8),int(first[1]+first[3]/2)))
                assert all(abs(a-b)<=2 for a,b in zip(actual,wanted)),("scrolling to start did not update active chapter",actual,wanted)
            ui.tap(trigger)
            # Files remains independent on the left, and Outline sits right of the reading pane.
            ui.tap("workspace-toggle");ui.tap("files-open-folder");eventually(lambda:chooser(ui),"picker not shown")
            ui.rpc("input",{"event":{"t":0,"type":"file-dialog","path":str(root)}})
            eventually(lambda:node(ui,doc.name),"Files tree did not mount")
            ui.tap(trigger);ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            files=geometry(ui,"files-panel");outline=geometry(ui,panel);reading=geometry(ui,key)
            assert files[0]+files[2]<=reading[0]+2 and reading[0]+reading[2]<=outline[0]+2,(files,outline,reading)
            file_frame=snap(ui,out,f"{theme}-{width}-files-outline")
            # No duplicate More action; Local history is reached through the tab.
            ui.tap("more");eventually(lambda:live(ui,key="exit"),"More menu not open")
            assert not live(ui,key="outline")
            ui.tap("more");ui.rpc("input",{"events":[dict(t=0,type="tap",button="secondary",key=tab)]})
            eventually(lambda:live(ui,key="tab-local-history"),"tab local history entry missing")
            ui.tap("tab-local-history");eventually(lambda:live(ui,key="history-sidebar"),"history route failed")
            ui.tap("history-back");eventually(lambda:live(ui,key=panel),"outline not restored after history")
            assert tabs(ui)==original_tabs and doc.read_text()==body
            return {"theme":theme,"width":width,"collapsed":collapsed,"expanded":expanded,"selected":selected,"scroll_highlight":followed,"files_outline":file_frame,"body_unchanged":True,"history_context_only":True,"reading_width_restored":True}
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
    results=[run(a.binary.resolve(),a.out,theme,width) for theme,width in (("light",1440),("dark",900))]
    (a.out/"result.json").write_text(json.dumps(results,indent=2)+"\n");print(json.dumps(results,indent=2))
