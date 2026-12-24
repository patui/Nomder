#!/usr/bin/env python3
"""Real ordinary-app before/after palette proof; no synthetic UI painting."""
import argparse,hashlib,json,runpy,shutil,tempfile
from pathlib import Path
from PIL import Image
h=runpy.run_path(str(Path(__file__).with_name("verify-files-workspace.py")))
Inspector,live,node,chooser,eventually,choose_dark,tabs=(h[k] for k in ("Inspector","live","node","chooser","eventually","choose_dark","tabs"))
SAMPLES={"titlebar":(400,15),"tab_chrome":(1100,70),"files":(26,760),"reading":(1320,750)}
def run(binary,out,theme,version):
    body=("# Architecture overview\n\nNomder is a native Markdown workspace for technical notes and long-form documentation.\n\n"
          "## Core principles\n\n- **Local-first storage** — Work directly with your Markdown files.\n"
          "- **Native rendering** — Clear typography and responsive navigation.\n"
          "- **Version history** — Review, compare, and restore local snapshots.\n\n"
          "## Rendering pipeline\n\nThe preview is rendered directly in the native application.\n\n"
          "```rust\nfn render(document: &Document) {\n    let blocks = document.visible_blocks();\n    preview.draw(blocks);\n}\n```\n\n"
          "## Release checklist\n\n- [x] All changes reviewed\n- [ ] Validate the next release\n")
    with tempfile.TemporaryDirectory(prefix="nomder-palette-real-") as d:
        t=Path(d);root=t/"Documentation";other=t/"Technical Notes"
        (root/"Architecture").mkdir(parents=True);(root/"Guides").mkdir();(other/"Research").mkdir(parents=True)
        doc=root/"Architecture"/"Architecture.md";doc.write_text(body)
        (root/"Architecture"/"Rendering pipeline.md").write_text("# Pipeline")
        (root/"Guides"/"Getting started.md").write_text("# Guide")
        (other/"Research"/"Notes.md").write_text("# Notes")
        with Inspector(binary,t/"host",[doc],watching=False,size=(1440,900),scale=1,theme=theme) as ui:
            ui.rpc("hello",timeout=45);ui.wait("Architecture overview",seconds=15)
            if theme=="dark":choose_dark(ui)
            before=tabs(ui)
            if not live(ui,key="files-panel"):ui.tap("workspace-toggle")
            for folder in (root,other):
                eventually(lambda:live(ui,key="files-more"),"Files panel missing")
                if live(ui,key="files-open-folder"):ui.tap("files-open-folder")
                else:
                    ui.tap("files-more");eventually(lambda:live(ui,key="workspace-add-folder"),"Files header menu missing");ui.tap("workspace-add-folder")
                eventually(lambda:chooser(ui),"folder chooser absent")
                ui.rpc("input",{"event":{"t":0,"type":"file-dialog","path":str(folder)}})
                eventually(lambda:node(ui,folder.name),"root missing")
            for name in ("Architecture","Research"):
                branch=eventually(lambda:node(ui,name),"branch missing")
                if not branch.get("expanded"):ui.tap(branch["key"])
            item=eventually(lambda:node(ui,"Architecture.md"),"active row missing");ui.tap(item["key"])
            assert before==tabs(ui)
            ui.rpc("input",{"event":{"t":0,"type":"move","x":1420,"y":870}})
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            file=ui.folder/"palette.png";ui.rpc("snap",{"path":str(file)},timeout=30)
            frame=out/f"{version}-{theme}.png";shutil.copyfile(file,frame)
            im=Image.open(frame).convert("RGB");assert im.size==(1440,900)
            colors={name:list(im.getpixel(point)) for name,point in SAMPLES.items()}
            # The undisturbed reading canvas remains white or dark, and the title
            # / sidebar neutral. Compare exact known solid body samples below.
            if version=="candidate":
                expected={"titlebar":[247,247,247],"tab_chrome":[247,247,247],"files":[247,247,247],"reading":[255,255,255]} if theme=="light" else {"titlebar":[42,43,45],"tab_chrome":[42,43,45],"files":[42,43,45],"reading":[30,31,34]}
                for name,rgb in expected.items():
                    assert all(abs(a-b)<=2 for a,b in zip(colors[name],rgb)),(theme,name,colors[name],rgb)
            assert doc.read_text()==body
            return {"theme":theme,"version":version,"pixels":colors,"source_unchanged":True,"tab_ids_preserved":True,"sha256":hashlib.sha256(frame.read_bytes()).hexdigest()}
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--baseline",type=Path,required=True);p.add_argument("--candidate",type=Path,required=True);p.add_argument("--out",type=Path,required=True);a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
    r=[run(exe.resolve(),a.out,theme,version) for theme in ("light","dark") for version,exe in (("baseline",a.baseline),("candidate",a.candidate))]
    (a.out/"result.json").write_text(json.dumps(r,indent=2)+"\n");print(json.dumps(r,indent=2))
