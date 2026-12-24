#!/usr/bin/env python3
"""Actual visual proof: one workspace separation, no nested Files frame/footer line."""
import argparse,json,runpy,tempfile
from pathlib import Path
from PIL import Image
h=runpy.run_path(str(Path(__file__).with_name("verify-multi-root-files.py")))
Inspector,folder,node,live,tap,eventually,save=[h[k] for k in ("Inspector","folder","node","live","tap","eventually","save")]

def run(a,width,dark):
    with tempfile.TemporaryDirectory(prefix="nomder-files-borderless-") as d:
        t=Path(d);root=t/"Documentation";(root/"Architecture").mkdir(parents=True)
        active=root/"Architecture"/"Architecture.md";active.write_text("# Architecture overview\n\nA native Markdown workspace for technical documents.\n\n## Core principles\n\n- Local-first storage\n- Native rendering\n")
        neighbor=root/"Release notes.md";neighbor.write_text("# Release notes")
        with Inspector(a.binary.resolve(),t/"host",[active,neighbor],watching=False,size=(width,900),scale=1,theme="dark" if dark else "light") as ui:
            ui.rpc("hello",timeout=45)
            if dark:
                tap(ui,"more");tap(ui,"settings");tap(ui,"settings-dark");tap(ui,"settings-back")
            if not live(ui,key="files-panel"):tap(ui,"workspace-toggle")
            folder(ui,root);tap(ui,eventually(lambda:node(ui,"Architecture"),"nested folder absent")["key"])
            target=eventually(lambda:node(ui,active.name),"file row absent");tap(ui,target["key"]);ui.wait("Architecture overview",seconds=15)
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            frame=live(ui,key="files-tree-frame");panel=live(ui,key="workspace-sidebar");files_panel=live(ui,key="files-panel");selected=node(ui,active.name)
            assert frame and panel and files_panel and selected
            # The bottom footer (Add folder / Import) moved into the Files header menu.
            assert not live(ui,key="files-open-folder") and not live(ui,key="files-import"),"Files bottom footer must be gone"
            f=frame["rect"];b=panel["rect"];fp=files_panel["rect"];r=selected["rect"]
            assert fp[1]+fp[3]-(f[1]+f[3])<=9,("tree does not extend to the sidebar bottom",fp,f)
            content=live(ui,key="workspace-content")["rect"]
            shot=save(ui,a.out,"dark" if dark else "light")
            with Image.open(a.out/("dark.png" if dark else "light.png")) as im:
                pix=im.convert("RGB")
                x=int(f[0]);ym=int(f[1]+f[3]/2)
                frame_edge=pix.getpixel((x,ym));inside=pix.getpixel((x+2,ym))
                selected_color=pix.getpixel((int(r[0]+r[2]-12),int(r[1]+r[3]/2)))
                sam=max(30,int(f[0]+26))
                gap=range(max(0,int(f[1]+f[3])+1),max(0,int(fp[1]+fp[3])-1))
                footer_gap=[pix.getpixel((sam,y)) for y in gap]
                sidebar=pix.getpixel((int(b[0]+b[2]/2),int(f[1]+f[3]-20)))
                cx,cy=map(int,content[:2]);corner=pix.getpixel((cx,cy))
                top=pix.getpixel((cx+28,cy));left=pix.getpixel((cx,cy+28))
                header=pix.getpixel((cx+28,cy+6))
            if a.red:
                assert frame.get("borderColor") and frame_edge!=inside,(frame,frame_edge,inside)
            else:
                assert not frame.get("borderColor") and frame.get("radius",0)==0,(frame,frame_edge,inside)
                assert frame_edge==inside==sidebar,(frame_edge,inside,sidebar)
                wanted=(52,54,57) if dark else (233,234,235)
                assert all(abs(x-y)<=2 for x,y in zip(selected_color,wanted)),(selected_color,wanted)
                assert all(c==sidebar for c in footer_gap),(footer_gap,sidebar)
                assert live(ui,key="files-more") and not live(ui,key="files-import") and not live(ui,key="files-open-folder")
            if a.corner:
                reading=(30,31,34) if dark else (255,255,255)
                divider=(56,57,59) if dark else (230,230,230)
                assert corner==sidebar,(corner,sidebar)
                assert top==left==divider,(top,left,divider)
                assert header==reading,(header,reading)
                tap(ui,"workspace-toggle")
                eventually(lambda:not live(ui,key="files-panel"),"Files sidebar did not collapse")
                ui.wait("Architecture overview",seconds=15)
                collapsed=eventually(lambda:(r["rect"] if (r:=live(ui,key="workspace-content")) and r["rect"][0]<2 else None),"Document did not expand")
                assert collapsed[0]<2 and collapsed[2]>content[2],(content,collapsed)
                save(ui,a.out,"dark-collapsed" if dark else "light-collapsed")
            return {"width":width,"dark":dark,"frame":f,"sidebar":b,"frame_edge":frame_edge,"inside":inside,"selection":selected_color,"footer_gap":footer_gap,"corner":corner,"top":top,"left":left,"header":header,"snapshot":shot}
if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);p.add_argument("--red",action="store_true");p.add_argument("--corner",action="store_true");a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
    result=[run(a,1260,False),run(a,1000,True)];(a.out/"result.json").write_text(json.dumps(result,indent=2)+"\n");print(json.dumps(result,indent=2))
