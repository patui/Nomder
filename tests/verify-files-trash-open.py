#!/usr/bin/env python3
"""Real Files tree: right-click does not open, clean opened files may be trashed."""
import argparse,json,runpy,tempfile
from pathlib import Path
h=runpy.run_path(str(Path(__file__).with_name("verify-multi-root-files.py")))
Inspector,folder,node,live,tap,eventually,context,save=[h[k] for k in ("Inspector","folder","node","live","tap","eventually","context","save")]

def run(a):
    with tempfile.TemporaryDirectory(prefix="nomder-files-trash-open-") as d:
        t=Path(d);root=t/"Project";root.mkdir()
        keep=root/"Keep.md";keep.write_text("# Keep unchanged\n")
        clean=root/"Clean.md";clean.write_text("# Clean open target\n")
        with Inspector(a.binary.resolve(),t/"host",[keep],watching=False,autosave=False,size=(1106,780)) as ui:
            ui.rpc("hello",timeout=45);ui.wait("Keep unchanged",seconds=15)
            if not live(ui,key="files-panel"):tap(ui,"workspace-toggle")
            folder(ui,root);target=eventually(lambda:node(ui,"Clean.md"),"file row missing")
            def opened():return any(n.get("role")=="tab" and n.get("label")=="Clean.md" for n in ui.tree())
            assert not opened()
            context(ui,target["key"])
            menu=eventually(lambda:live(ui,key="files-context-trash"),"trash menu absent on unopened file")
            assert not menu.get("disabled") and not opened(),"right click opened a file or disabled unopened item"
            ui.rpc("input",{"events":[dict(t=0,type="key",name="Escape")]})
            tap(ui,target["key"]);eventually(opened,"single click did not open file")
            context(ui,target["key"]);menu=eventually(lambda:live(ui,key="files-context-trash"),"trash menu absent on clean tab")
            if a.red:
                assert menu.get("disabled") and "item in use" in menu.get("label",""),menu
                assert clean.exists() and opened()
                save(ui,a.out,"clean-open-blocked")
                result={"right_click_did_not_open":True,"clean_open_trash_disabled":True}
            else:
                assert not menu.get("disabled"),menu
                tap(ui,"files-context-trash");eventually(lambda:live(ui,key="files-trash-apply"),"explicit confirmation missing")
                assert clean.exists() and opened()
                save(ui,a.out,"clean-confirm")
                tap(ui,"files-trash-cancel");assert clean.exists() and opened()
                # Dirty state must refuse the command and protect both buffer and original.
                tap(ui,"mode-editor");eventually(lambda:live(ui,key="input"),"source editor absent")
                ui.tap("input");ui.rpc("input",{"events":[dict(t=0,type="key",name="Home",cmd=True),dict(t=.05,type="type",text="Unsaved ")]})
                eventually(lambda:(n:=live(ui,key="input")) and (n.get("text") or "").startswith("Unsaved "),"dirty source absent")
                context(ui,target["key"]);menu=eventually(lambda:live(ui,key="files-context-trash"),"dirty file action absent")
                assert menu.get("disabled") and clean.read_text()=="# Clean open target\n",menu
                result={"right_click_did_not_open":True,"clean_open_can_confirm_cancel":True,"dirty_protected":True}
            return result
if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);p.add_argument("--red",action="store_true");a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
    result=run(a);(a.out/"result.json").write_text(json.dumps(result,indent=2)+"\n");print(json.dumps(result))
