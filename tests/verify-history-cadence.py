#!/usr/bin/env python3
"""Actual product capture cadence: saved bytes, no-edit, idle, and continuous."""
import argparse, json, runpy, tempfile, time
from pathlib import Path

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    p.add_argument("--repo-tests",type=Path,default=Path(__file__).parent);p.add_argument("--red",action="store_true")
    p.add_argument("--periodic",action="store_true")
    a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
    c=runpy.run_path(str(a.repo_tests/"verify-history-compare.py"))
    Inspector=c["inspector"].Inspector;tap,replace,wait,rows,node,text,paint=[c[k] for k in ("tap","replace","wait","rows","node","text_","paint")]
    with tempfile.TemporaryDirectory(prefix="nomder-history-cadence-") as d:
        root=Path(d); doc=root/"Cadence.md";doc.write_text("# Initial\n")
        with Inspector(a.binary.resolve(),root/"host",[doc],watching=False,autosave=True,scale=1,size=(1280,860),duration=300) as ui:
            ui.rpc("hello",timeout=45);ui.rpc("wait",{"idle":True,"timeout":20},timeout=30)
            tap(ui,"mode-editor")
            def open_history():
                tap(ui,"tab-local-history");wait(lambda:node(ui,"history-sidebar"),"history did not open")
                ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            def back():
                tap(ui,"history-back");wait(lambda:node(ui,"input") and not node(ui,"history-sidebar"),"return to editor failed")
            def save(label):
                expected="# "+label+"\n"
                replace(ui,"input",expected);wait(lambda:doc.read_text()==expected,"850ms automatic save did not complete")
                return time.monotonic()
            open_history()
            assert not rows(ui),"opening without editing produced a version"
            if not a.red:
                time.sleep(32)
                assert not rows(ui),"idle without editing produced a version"
            no_edit=len(rows(ui));back()
            if not a.red:
                c["key"](ui,"s",cmd=True);open_history()
                assert not rows(ui),"unchanged explicit Save produced a version"
                back()
            for i in range(1,6):save("Change "+str(i))
            open_history()
            wait(lambda: text(ui,"Original on disk"),"original baseline missing")
            count=len(rows(ui))
            if a.red:
                assert count>=5,("old per-save density not reproduced",count)
            else:
                assert count==1,("too many automatic points before idle",count)
            paint(ui,a.out,"five-saves")
            back()
            result={"red":a.red,"no_edit_rows":no_edit,"five_saves_visible_rows":count}
            if not a.red:
                # A final current snapshot is intentionally hidden by timeline.
                # A subsequent edit makes the saved idle version a real diff.
                time.sleep(32)
                save("After idle")
                open_history()
                wait(lambda:len(rows(ui))==2,"idle final snapshot absent or duplicate")
                result["after_idle_rows"]=len(rows(ui));paint(ui,a.out,"after-idle")
                back()
                if a.periodic:
                    started=time.monotonic();n=0
                    while time.monotonic()-started<126:
                        n+=1;save("Continuous "+str(n))
                        time.sleep(8)
                    save("After period")
                    open_history()
                    wait(lambda:len(rows(ui))>=3,"periodic snapshot not materialized")
                    assert len(rows(ui))<=4,("periodic points excessive",len(rows(ui)))
                    result["periodic_visible_rows"]=len(rows(ui));paint(ui,a.out,"periodic")
            (a.out/"result.json").write_text(json.dumps(result,indent=2)+"\n")
            print(json.dumps(result,indent=2))
if __name__=="__main__":main()
