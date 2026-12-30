#!/usr/bin/env python3
"""Actual app gate for contextual, unselected formatting. Synthetic source only."""
import argparse,json,runpy
from pathlib import Path

BASE="# Nosub 首轮接入 audio.cpp 实施方案\n\n**范围: Windows x64 CPU; 状态: 实施方案。**\n**关联事项:** [issue](https://example.test/issue/262)。\n\n## 1. 选型与交付范围\n\n**天气**\n\n*你是*\n\n~~我的还不错~~\n\n- 你的好处\n- 真的还不错\n"
INLINE={"bold":"**text**","italic":"*text*","strike":"~~text~~","code":"`text`"}
BLOCK=["rule","code-block","table","math","mermaid"]
def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);p.add_argument("--red",action="store_true")
    a=p.parse_args();a.out=a.out.resolve();a.out.mkdir(parents=True,exist_ok=False)
    h=runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
    Inspector,node,key,raw,until,screenshot=[h[k] for k in ("Inspector","node","key","raw_source","until","screenshot")]
    result={}
    cases=[("list-tail-one",BASE),("list-tail-two",BASE+"\n"),("list-tail-three",BASE+"\n\n")]
    if not a.red:
        cases += [("nested-crlf","- Root\r\n  - Leaf\r\n\r\n"),("ordered","3. One\n4. Two\n\n"),("task","- [x] Done\n- [ ] Next\n\n"),("table","|a|b|\n|---|---|\n|1|2|\n\n"),("quote","> Quote\n\n"),("closed-fence","```md\ntext\n```\n\n")]
    norm=lambda s:s.replace("\r\n","\n")
    def run(name,source,actions,eligible,width=1440):
        t=a.out/name;t.mkdir()
        doc=t/"Fixture.md";doc.write_bytes(source.encode())
        with Inspector(a.binary.resolve(),t/"host",[doc],watching=False,autosave=False,scale=1,size=(width,900),duration=180) as ui:
            ui.rpc("hello",timeout=45);ui.rpc("wait",{"idle":True,"timeout":20},timeout=30)
            ui.rpc("input",{"events":[dict(t=0,type="tap",key="mode-editor")]},timeout=60)
            until(lambda:node(ui,"markdown-format-toolbar"),"no toolbar")
            assert not node(ui, "format-menu-trigger") and not node(ui, "table-actions-trigger"), "hidden More/Table entry is rendered"
            ui.tap("input");raw(ui,source);per={}
            for action in actions:
                key(ui,"End",cmd=True)
                if action.startswith("shortcut:"):
                    key(ui,action.split(":")[1],cmd=True)
                elif action.startswith("menu:"):
                    ui.tap("format-" + action.split(":")[1])  # direct button; More hidden (#42)
                else:
                    ui.tap("format-"+action)
                ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
                if action=="table":
                    # Eligible positions open a picker without mutating bytes. At
                    # protected positions some versions open it then refuse on commit.
                    if eligible:
                        until(lambda:node(ui,"table-grid-cell-2-2"),"eligible caret did not open picker")
                    if node(ui,"table-grid-cell-2-2"):
                        raw(ui,source);ui.tap("table-grid-cell-2-2")
                        ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
                text=node(ui,"input").get("text") or ""
                notice=node(ui,"format-notice")
                if eligible:
                    assert norm(text)!=norm(source),(name,action,notice)
                    assert norm(text).startswith(norm(source)),(name,action,text[-160:])
                    assert not notice,(name,action,notice)
                    inline_action={"shortcut:b":"bold","shortcut:i":"italic","menu:strike":"strike","menu:code":"code"}.get(action,action)
                    if action=="table":
                        prior=norm(source);leading="" if prior.endswith("\n\n") else "\n"
                        assert norm(text)==prior+leading+"|  |  |\n|---|---|\n|  |  |\n",(name,text[-120:])
                    if inline_action in INLINE:
                        assert norm(text)==norm(source)+INLINE[inline_action],(name,action,text[-120:])
                        # Actual placeholder selection, not just markup inserted.
                        ui.rpc("input",{"events":[dict(t=0,type="type",text="中文")]})
                        raw(ui,source+INLINE[inline_action].replace("text","中文"))
                        key(ui,"z",cmd=True);raw(ui,source+INLINE[inline_action])
                    key(ui,"z",cmd=True);raw(ui,source)
                else:
                    assert norm(text)==norm(source),(name,action,text[-160:])
                    assert notice,(name,action,"missing refusal")
                per[action]={"changed":eligible,"original_untouched":doc.read_bytes()==source.encode()}
                assert per[action]["original_untouched"]
            if name=="list-tail-two":screenshot(ui,a.out/("old-refusal.png" if a.red else "fixed-source.png"))
            return per
    for name,source in cases: result[name]=run(name,source,list(INLINE)+(BLOCK if not a.red else ["rule"]),not a.red)
    if not a.red:
        result["unclosed-fence"]=run("unclosed-fence","```md\ninside\n\n",list(INLINE)+BLOCK,False)
        result["table-without-blank"]=run("table-without-blank","|a|b|\n|---|---|\n|1|2|\n",list(INLINE),False)
        result["narrow-keyboard-more"]=run("narrow-keyboard-more",BASE+"\n",["shortcut:b","shortcut:i"],True,580)
    (a.out/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    print(json.dumps({"red":a.red,"cases":len(result),"command_checks":sum(map(len,result.values()))},indent=2))
if __name__=="__main__":main()
