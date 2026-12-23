#!/usr/bin/env python3
"""Real editor command behavior with and without a selection and Markdown Enter."""
import argparse, json, runpy, tempfile
from pathlib import Path

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    p.add_argument("--repo-tests",type=Path,default=Path(__file__).parent);p.add_argument("--red",action="store_true")
    p.add_argument("--case",choices=("format","lists","all"),default="all")
    a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
    h=runpy.run_path(str(a.repo_tests/"verify-format-toolbar.py"))
    Inspector,node,until,key,raw_source,screenshot=[h[k] for k in ("Inspector","node","until","key","raw_source","screenshot")]
    result={}
    def enter(ui,text):
        key(ui,"End",cmd=True);key(ui,"Enter");raw_source(ui,text)
    cases=[
        ("bullet","- One","- One\n- "),
        ("number","3. One","3. One\n4. "),
        ("task","- [x] Done","- [x] Done\n- [ ] "),
        ("nested","- Root\n  - Leaf","- Root\n  - Leaf\n  - "),
        ("empty","- ",""),
        ("midline","- One","- O\n- ne"),
        ("crlf","- One\r\n- Two","- One\r\n- Two\r\n- "),
        ("plain","Plain paragraph","Plain paragraph\n"),
        ("fence","```text\n- Literal","```text\n- Literal\n"),
    ]
    if a.case in ("lists","all"):
        for name,source,target in cases:
            with tempfile.TemporaryDirectory(prefix="nomder-list-enter-") as d:
                t=Path(d);doc=t/"List.md";doc.write_bytes(source.encode())
                with Inspector(a.binary.resolve(),t/"host",[doc],watching=False,autosave=False,size=(1106,720),scale=1) as ui:
                    ui.rpc("hello",timeout=45);ui.rpc("wait",{"idle":True,"timeout":20},timeout=30);ui.rpc("input",{"events":[dict(t=0,type="tap",key="mode-editor")]},timeout=60)
                    until(lambda:node(ui,"input"),"source absent")
                    ui.tap("input")
                    old=source+"\n"+("  " if name=="nested" else "")
                    if name=="midline":
                        key(ui,"Home",cmd=True)
                        for _ in range(3):key(ui,"Right")
                        key(ui,"Enter");raw_source(ui,"- O\nne" if a.red else target)
                    else:enter(ui,old if a.red else target)
                    if not a.red:
                        key(ui,"z",cmd=True);raw_source(ui,source)
                    assert doc.read_bytes()==source.encode()
                    result[name]={"red":a.red,"source_untouched":True}
    if a.case in ("format","all"):
        with tempfile.TemporaryDirectory(prefix="nomder-caret-format-") as d:
            t=Path(d);doc=t/"Empty.md";doc.write_text("\n")
            with Inspector(a.binary.resolve(),t/"host",[doc],watching=False,autosave=False,size=(1440,900),scale=1) as ui:
                ui.rpc("hello",timeout=45);ui.rpc("wait",{"idle":True,"timeout":20},timeout=30);ui.rpc("input",{"events":[dict(t=0,type="tap",key="mode-editor")]},timeout=60);until(lambda:node(ui,"format-bold"),"toolbar absent")
                ui.tap("input");key(ui,"Home",cmd=True);ui.tap("format-bold")
                if a.red:
                    raw_source(ui,"\n");until(lambda:node(ui,"format-notice"),"old selection restriction not observed")
                else:
                    raw_source(ui,"**text**\n")
                    screenshot(ui,a.out/"starter.png")
                    ui.rpc("input",{"events":[dict(t=0,type="type",text="Alpha")]})
                    raw_source(ui,"**Alpha**\n")
                    screenshot(ui,a.out/"typed.png")
                    key(ui,"z",cmd=True);raw_source(ui,"**text**\n")
                    key(ui,"z",cmd=True);raw_source(ui,"\n")
                    key(ui,"Home",cmd=True);key(ui,"i",cmd=True);raw_source(ui,"*text*\n")
                    key(ui,"z",cmd=True);raw_source(ui,"\n")
                    assert doc.read_text()=="\n"
                result["caret-bold"]={"red":a.red,"original_untouched":True}
    (a.out/"result.json").write_text(json.dumps(result,indent=2)+"\n");print(json.dumps(result,indent=2))
if __name__=="__main__":main()
