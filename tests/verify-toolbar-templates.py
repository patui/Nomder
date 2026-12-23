#!/usr/bin/env python3
"""Actual native template insertion and render/one-undo proof."""
import argparse,json,runpy,tempfile
from pathlib import Path
h=runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
Inspector,node,until,key,raw_source,screenshot=(h[k] for k in ("Inspector","node","until","key","raw_source","screenshot"))
def run(binary,out):
    with tempfile.TemporaryDirectory(prefix="nomder-toolbar-template-")as d:
        t=Path(d);doc=t/"Template.md";source="First\n\nLast\n";doc.write_text(source)
        with Inspector(binary,t/"host",[doc],watching=False,size=(1440,900),scale=1)as ui:
            ui.rpc("hello",timeout=45);ui.tap("mode-split")
            tab=until(lambda:next((n for n in ui.tree()if n.get("role")=="tab"and n.get("label")==doc.name),None),"document tab missing")
            doc_id=tab["key"].removeprefix("select-")
            controls={"format-code-block":("code","```text\ncode\n```"),"format-math":("math","$$\nx^2\n$$"),"format-mermaid":("mermaid","```mermaid\nflowchart TD\n  A[Start] --> B[End]\n```"),"format-table":("table","| Column 1 | Column 2 |\n| --- | --- |\n| Value |  |")}
            result={}
            for control,(name,body)in controls.items():
                until(lambda:node(ui,control),"missing "+control)
                ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down")
                ui.tap(control);expected="First\n\n"+body+"\n\nLast\n"
                raw_source(ui,expected)
                def preview():
                    view=node(ui,"scroll-"+doc_id)
                    return [n for n in ui.tree() if view and n.get("path","").startswith(view["path"]+"/")]
                if name=="code":until(lambda:any((n.get("key")or "").startswith("fold-code-")for n in preview()),"native code block did not render")
                if name=="mermaid":until(lambda:any((n.get("key")or "").startswith("zoom-diagram-")for n in preview()),"native Mermaid diagram did not render")
                if name=="table":until(lambda:any(n.get("role")=="table"for n in preview()),"native table did not render")
                ui.rpc("input",{"events":[dict(t=0,type="move",x=1400,y=850)]})
                result[name]=screenshot(ui,out/(name+".png"))
                assert doc.read_text()==source
                key(ui,"z",cmd=True);raw_source(ui,source)
            ui.tap("input");key(ui,"Home",cmd=True);key(ui,"End",shift=True);ui.tap("format-checked-task")
            raw_source(ui,"- [x] First\n\nLast\n")
            until(lambda:any(n.get("role")=="checkbox"for n in preview()),"native checklist not rendered")
            result["checked"]=screenshot(ui,out/"checked.png")
            key(ui,"z",cmd=True);raw_source(ui,source);assert doc.read_text()==source
            return {"one_step_undo":True,"original_untouched":True,"frames":result}
def narrow(binary,out):
    with tempfile.TemporaryDirectory(prefix="nomder-toolbar-template-narrow-") as d:
        t=Path(d);doc=t/"Template.md";source="First\n\nLast\n";doc.write_text(source)
        with Inspector(binary,t/"host",[doc],watching=False,size=(580,900),scale=1,theme="dark") as ui:
            ui.rpc("hello",timeout=45);ui.tap("mode-split")
            until(lambda:node(ui,"format-menu-trigger"),"compact More menu missing")
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            assert not node(ui,"format-math"),"narrow layout unexpectedly crowded"
            ui.tap("more");ui.tap("settings")
            until(lambda:node(ui,"settings-dark"),"dark settings absent")
            ui.tap("settings-dark");ui.tap("settings-back")
            until(lambda:node(ui,"format-menu-trigger"),"toolbar did not return")
            ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down")
            key(ui,"F6");until(lambda:(n:=node(ui,"format-menu-trigger")) and n.get("focused"),"F6 did not focus More")
            key(ui,"Enter")
            menu_keys=["format-menu-code-block","format-menu-math","format-menu-mermaid","format-menu-table","format-menu-checked-task"]
            until(lambda:all(node(ui,k) for k in menu_keys),"new commands missing in More")
            frame=screenshot(ui,out/"narrow-menu-dark.png")
            ui.tap("format-menu-math");raw_source(ui,"First\n\n$$\nx^2\n$$\n\nLast\n")
            key(ui,"z",cmd=True);raw_source(ui,source)
            assert doc.read_text()==source
            return {"all_templates_in_more":True,"keyboard_route":True,"one_step_undo":True,"frame":frame}

if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
    r={"wide":run(a.binary.resolve(),a.out),"narrow":narrow(a.binary.resolve(),a.out)};(a.out/"result.json").write_text(json.dumps(r,indent=2)+"\n");print(json.dumps(r,indent=2))
