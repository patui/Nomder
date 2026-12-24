#!/usr/bin/env python3
"""Real wide toolbar icon grouping, independent heading and direct safe commands."""
import argparse,json,runpy,tempfile
from pathlib import Path
h=runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
Inspector,node,until,key,raw_source,screenshot=(h[k] for k in ("Inspector","node","until","key","raw_source","screenshot"))
ORDER=["format-bold","format-italic","format-strike","format-heading-trigger","format-rule","format-quote","format-bullet","format-number","format-task","format-link","format-image","format-code","format-visibility"]
HIDDEN=["format-menu-trigger","table-actions-trigger"]  # More and Table entries hidden for now (#42)
def run(binary,out,dark):
    with tempfile.TemporaryDirectory(prefix="nomder-toolbar-design-")as d:
        t=Path(d);doc=t/"Architecture.md";source="Alpha\n\nBeta\n";doc.write_text(source)
        with Inspector(binary,t/"host",[doc],watching=False,size=(1440,900),scale=1,theme="dark" if dark else "light")as ui:
            ui.rpc("hello",timeout=45);ui.tap("mode-editor")
            if dark:
                ui.tap("more");ui.tap("settings");until(lambda:node(ui,"settings-dark"),"settings absent");ui.tap("settings-dark");ui.tap("settings-back")
            until(lambda:all(node(ui,k)for k in ORDER),"wide toolbar lacks a supported direct command")
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            rects={k:node(ui,k)["rect"]for k in ORDER}
            for a,b in zip(ORDER,ORDER[1:]):
                assert rects[a][0]+rects[a][2]<=rects[b][0]+1,(a,b,rects)
            assert all(25<=rects[k][2]<=45 for k in ORDER[:-1]),rects
            assert not any(node(ui,k) for k in HIDDEN),"hidden More/Table entry is rendered"
            ui.rpc("input",{"events":[dict(t=0,type="move",x=1410,y=800)]})
            frame=screenshot(ui,out/("dark-toolbar.png" if dark else "light-toolbar.png"))
            band=node(ui,"markdown-format-toolbar")["rect"];outline=node(ui,"outline-direct")["rect"]
            sourcebox=next(n for n in ui.tree() if (n.get("key")or "").startswith("editor-scroll-"))["rect"]
            assert outline[1]>=band[1] and outline[1]+outline[3]<=band[1]+band[3]+1 and outline[1]+outline[3]<=sourcebox[1]+1,(outline,band,sourcebox)

            ui.tap("input");key(ui,"Home",cmd=True);ui.tap("format-heading-trigger")
            until(lambda:node(ui,"format-heading-h2"),"dedicated heading dropdown not present")
            ui.tap("format-heading-h2");raw_source(ui,"## Alpha\n\nBeta\n");key(ui,"z",cmd=True);raw_source(ui,source)
            ui.tap("input");key(ui,"Home",cmd=True);key(ui,"End",shift=True)
            ui.tap("format-link");until(lambda:node(ui,"format-insert-label"),"direct link dialog absent")
            label_node=node(ui,"format-insert-label")
            # Rune TextInput's keyed outer element owns the form, its native
            # editable child publishes actual text in the inspector tree.
            label_path=label_node["path"]
            fields=[n for n in ui.tree() if n.get("path","").startswith(label_path)]
            assert any(n.get("text")=="Alpha" for n in fields),fields
            ui.tap("format-insert-destination");ui.rpc("input",{"events":[dict(t=0,type="type",text="https://example.test/path")]})
            ui.tap("format-insert-submit");raw_source(ui,"[Alpha](<https://example.test/path>)\n\nBeta\n")
            key(ui,"z",cmd=True);raw_source(ui,source)
            ui.tap("format-image");until(lambda:node(ui,"format-insert-cancel"),"direct image dialog absent")
            ui.tap("format-insert-cancel");raw_source(ui,source)
            ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down");ui.tap("format-rule")
            raw_source(ui,"Alpha\n\n---\n\nBeta\n");key(ui,"z",cmd=True);raw_source(ui,source)
            assert doc.read_text()==source
            ui.tap("format-link");until(lambda:node(ui,"format-insert-cancel"),"direct link dialog absent")
            ui.tap("format-insert-cancel");raw_source(ui,source)
            ui.tap("mode-preview");until(lambda:not node(ui,"markdown-format-toolbar"),"toolbar visible in reading mode")
            return {"dark":dark,"screenshot_sha":frame,"direct_source_commands":True,"original_unchanged":True,"read_toolbar_hidden":True,"rects":rects}
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
    results=[run(a.binary.resolve(),a.out,dark)for dark in (False,True)]
    (a.out/"result.json").write_text(json.dumps(results,indent=2)+"\n");print(json.dumps(results,indent=2))
