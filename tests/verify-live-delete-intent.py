#!/usr/bin/env python3
"""#107 exact native Live deletion + accessible genuine recovery.

Synthetic fixtures only; actual pointer/keyboard/clipboard and Rune Vulkan
windows. Baseline reports behavior and never counts a harness error as a red.
The candidate distinguishes accepted canonical transactions from explicitly
unsupported complex ranges; a safe refusal is not claimed as functionality.
"""
import argparse,hashlib,json,runpy,time,traceback
from pathlib import Path
BOM=b"\xef\xbb\xbf";H={};T={};R={}
def c(name,*a,**kw):return H[name](*a,**kw)
def t(name,*a,**kw):return T[name](*a,**kw)
def evt(ui,**kw):return c("event",ui,**kw)
def key(ui,k,**mods):return c("key",ui,k,**mods)
def node(ui,k):return c("node",ui,k)
def no_pending(ui):c("until",lambda:not node(ui,"live-pending") and not node(ui,"live-pending-cell"),"pure deletion manufactured pending")
def sha(data):return hashlib.sha256(data).hexdigest()
def screen(ui,run,name):c("screenshot",ui,run/(name+".png"))
def save(ui,path,want):
    key(ui,"s",cmd=True);c("until",lambda:path.read_bytes()==BOM+want.encode(),"exact canonical Save mismatch")
def prep(helpers):
    global H,T,R
    H=runpy.run_path(str(helpers/"verify-live-boundaries.py"));H["bind"](helpers)
    g=H["bind"].__globals__;g["HELPER_DIR"]=helpers
    H=g
    r=runpy.run_path(str(helpers/"verify-live-rich-cells.py"));r["bind"](helpers)
    R=r["bind"].__globals__;T=R["T"]
    return runpy.run_path(str(helpers/"live-newline-trace.py"))["attach"]

def field(ui):return c("field",ui)
def exact(ui,p,raw,shown,selection=None):
    c("display",ui,shown)
    if selection is not None:c("selected",ui,selection)
    assert p.read_bytes()==BOM+raw.encode()
def pending(ui):return node(ui,"live-pending") or node(ui,"live-pending-cell")
def actual_status(ui):return [e["text"] for e in ui.tree() if e.get("text") and any(x in e["text"] for x in ("Cannot safely delete","Unapplied","unapplied","Markdown is unchanged","Finish the current"))]
def classification(ui,p,raw,want):
    blocked=bool(pending(ui));key(ui,"s",cmd=True);c("idle",ui)
    actual=p.read_bytes()
    if not blocked and actual==BOM+raw.encode() and want!=raw:
        # Wait for a real asynchronous Save only when the edit did not show
        # a refusal. Never turn a changed unexpected payload into acceptance.
        until=time.monotonic()+2.0
        while time.monotonic()<until and actual==BOM+raw.encode():
            time.sleep(.05);actual=p.read_bytes()
    if blocked:
        assert actual==BOM+raw.encode()
        return "pending_locked"
    if actual==BOM+want.encode() and want!=raw:return "accepted_exact"
    if actual==BOM+raw.encode():return "unchanged_no_lock"
    raise AssertionError(("unexpected source hash",sha(actual),sha((BOM+raw.encode()))))

def main_delete(binary,run,trace,raw,shown,needle,want,action,reverse=False,word=False,full=False,refusal=False,baseline=False,size=(1120,860),wrapped=False):
    run.mkdir();p=run/"Actual.md";p.write_bytes(BOM+raw.encode());a=shown.index(needle);lo=len(shown[:a].encode());hi=lo+len(needle.encode())
    # Authentic pointer and drag geometry. Word gestures use the actual
    # collapsed endpoint a user would reach before Ctrl+Backspace/Delete.
    sel=[hi,lo] if reverse else [lo,hi]
    expected_visible=shown[:a]+shown[a+len(needle):]
    if word:sel=[hi,hi] if action=="Backspace" else [lo,lo]
    if full:sel=[0,len(shown.encode())]
    docs=[p];sink=run/"Clipboard.md";seed=run/"Seed.md"
    if action=="Cut":sink.write_bytes(BOM+b"target:\r\n");docs.append(sink)
    if refusal:seed.write_bytes(BOM+b"KEEP");docs.append(seed)
    with H["H"]["Inspector"](binary,run/"host",docs,watching=True,autosave=False,size=size,scale=1,theme="light",duration=180) as ui:
        ui.rpc("hello",timeout=45);observe=trace(ui,run,docs)
        if refusal:c("seed_clipboard",ui,seed)
        if len(docs)>1:c("tap_tab",ui,p.name)
        c("mode",ui,"live",shown)
        if full:
            ui.tap("input");key(ui,"a",cmd=True);c("selected",ui,sel)
        elif word:c("pointer",ui,sel[0]);c("selected",ui,sel)
        else:
            drag=c("drag_between",ui,*sel)
            if wrapped:
                x,y=drag["endpoint_carets"]
                assert abs(x[1]-y[1])>max(x[3],y[3])*.75,"wrap fixture was not really multi-line"
        screen(ui,run,"before-native-delete")
        if action=="Cut":key(ui,"x",cmd=True)
        else:key(ui,action,**({"ctrl":True} if word else {}))
        c("idle",ui);screen(ui,run,"after-native-delete")
        result=classification(ui,p,raw,want)
        observe("observed_delete",dict(classification=result,prior=sel,status=actual_status(ui)))
        if baseline:
            if result=="pending_locked":
                old=field(ui).get("selection");ui.tap("mode-preview");c("idle",ui);assert pending(ui)
                ui.tap("live-discard");no_pending(ui);exact(ui,p,raw,shown,sel)
                c("mode",ui,"preview")
                return dict(classification=result,actual_blocked_selection=old,original_selection=sel)
            return dict(classification=result,source_hash=sha(p.read_bytes()))
        if refusal:
            assert result=="unchanged_no_lock",result
            exact(ui,p,raw,shown,sel);assert actual_status(ui),"no explicit boundary notice"
            # First prove continuation in the SAME mounted native editor:
            # no mode/tab change, new focus click or Discard can mask a lock.
            key(ui,"End",cmd=True);evt(ui,type="type",text="Q");c("idle",ui)
            no_pending(ui);c("display",ui,shown+"Q")
            # Only after real continuation inspect the canonical bytes in
            # Source, Undo, and verify original file remains untouched.
            typed_raw=raw[:-2]+"Q**" if raw.endswith("**") else raw+"Q"
            c("mode",ui,"editor",typed_raw);key(ui,"z",cmd=True);c("display",ui,raw);save(ui,p,raw)
            c("mode",ui,"live",shown);no_pending(ui)
            c("consume_seed",ui,seed);c("tap_tab",ui,p.name);c("mode",ui,"live",shown)
            c("history_empty",ui,run);c("mode",ui,"live",shown)
            c("mode",ui,"preview");c("mode",ui,"live",shown);no_pending(ui)
            return dict(classification="certified_refusal_not_feature_complete",selection=sel,unchanged=True,same_mounted_keyboard_recovered=True,clipboard_unchanged=True,history_empty=True)
        assert result=="accepted_exact",result
        c("display",ui,expected_visible);c("selected",ui,[lo,lo]);no_pending(ui)
        if action=="Cut":
            # Copy only the selected visible label, never hidden link target.
            c("tap_tab",ui,sink.name);c("mode",ui,"editor","target:\r\n")
            c("walk",ui,len("target:"));key(ui,"v",cmd=True)
            c("display",ui,"target:"+needle+"\r\n");save(ui,sink,"target:"+needle+"\r\n")
            c("tap_tab",ui,p.name);c("mode",ui,"live",expected_visible);c("selected",ui,[lo,lo])
        key(ui,"z",cmd=True);c("display",ui,shown);c("selected",ui,sel);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);c("display",ui,expected_visible);c("selected",ui,[lo,lo]);save(ui,p,want)
        screen(ui,run,"one-canonical-undo-redo");c("mode",ui,"preview");c("mode",ui,"editor",want);save(ui,p,want)
        assert p.read_bytes()==BOM+want.encode()
        return dict(classification=result,original_selection=sel,undo_redo=True,source_sha=sha(p.read_bytes()))

def reachable_tab(ui,filename):
    # A 420px window deliberately clips later tabs, particularly with
    # Files open. Use actual user horizontal wheel and click the presented
    # intersection instead of asking the inspector to activate an offscreen key.
    for _ in range(12):
        target=c("actual_tab",ui,filename);v=node(ui,"tabs-scroll");n=node(ui,target);assert v and n
        vx,vy,vw,vh=v["rect"];x,y,w,h=n["rect"]
        left,right=max(x,vx),min(x+w,vx+vw);top,bottom=max(y,vy),min(y+h,vy+vh)
        if right-left>=10 and bottom-top>=10:
            evt(ui,type="tap",x=(left+right)*.5,y=(top+bottom)*.5);c("idle",ui)
            return
        delta=-max(120.,vw) if x>=vx+vw else max(120.,vw)
        evt(ui,type="wheel",x=vx+vw*.5,y=vy+vh*.5,dx=delta,dy=0,precise=True);c("idle",ui)
    raise AssertionError("actual target tab never scrolled into view")

def narrow_recovery(binary,run,trace,baseline=False,files=False):
    run.mkdir();raw="# Heading\r\n\r\n**bold**";shown="Heading\r\n\r\nbold";p=run/"Actual.md";p.write_bytes(BOM+raw.encode())
    width=420; height=600
    sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    with H["H"]["Inspector"](binary,run/"host",[p,sink],watching=True,autosave=False,size=(width,height),scale=1,theme="light",duration=180)as ui:
        ui.rpc("hello",timeout=45);observe=trace(ui,run,[p,sink]);reachable_tab(ui,p.name);c("mode",ui,"live",shown)
        if files:
            ui.tap("workspace-toggle")
            c("until",lambda:node(ui,"narrow-files-drawer") and node(ui,"narrow-drawer-scrim"),"exclusive Files drawer not presented")
            screen(ui,run,"files-drawer-open")
            key(ui,"Escape")
            c("until",lambda:not node(ui,"narrow-files-drawer") and not node(ui,"narrow-drawer-scrim"),"Files drawer not dismissed")
        # The editor is reachable after the exclusive drawer closes, not underneath it.
        ui.tap("input");key(ui,"a",cmd=True);sel=field(ui)["selection"]
        evt(ui,type="paste",text="attempted replacement across protected roots");c("until",lambda:pending(ui),"genuine recovery not retained")
        screen(ui,run,"pending-before");ui.tap("mode-preview");c("idle",ui);assert pending(ui)
        buttons=[node(ui,k) for k in ("live-copy-pending","live-discard")]
        assert all(buttons)
        rects=[x["rect"] for x in buttons]
        reachable=all(0<=x and 0<=y and w>0 and h>0 and x+w<=width+1 and y+h<=height+1 for x,y,w,h in rects)
        observe("actual_recovery_geometry",dict(rects=rects,window=[width,height],reachable=reachable))
        if baseline:return dict(classification="baseline_recovery_visibility",reachable=reachable,rects=rects,unchanged=p.read_bytes()==BOM+raw.encode())
        assert reachable,rects
        ui.tap("live-copy-pending");assert pending(ui)
        # A pending text copy remains available to recover without losing
        # attempted content. Tab navigation isn't an implicit discard.
        reachable_tab(ui,sink.name);c("mode",ui,"editor","target:\r\n")
        c("walk",ui,len("target:"));key(ui,"v",cmd=True)
        attempted="target:attempted replacement across protected roots\r\n"
        c("display",ui,attempted);save(ui,sink,attempted)
        reachable_tab(ui,p.name);c("until",lambda:pending(ui),"tab switch silently discarded attempted input")
        if files:
            # Real mode refusal focuses Copy for a safe keyboard recovery
            # route, then Tab and Return explicitly activate Discard.
            ui.tap("mode-preview");c("idle",ui)
            c("until",lambda:(node(ui,"live-copy-pending")or{}).get("focused"),"mode refusal did not focus reachable recovery")
            key(ui,"Tab");c("until",lambda:(node(ui,"live-discard")or{}).get("focused"),"keyboard cannot reach discard")
            key(ui,"Enter")
        else:ui.tap("live-discard")
        no_pending(ui);exact(ui,p,raw,shown,sel)
        c("mode",ui,"preview");c("mode",ui,"live",shown);no_pending(ui)
        screen(ui,run,"recovered-after-explicit-action")
        return dict(classification="genuine_pending_recovered",reachable=reachable,rects=rects,unchanged=True,clipboard_exact=True)

def cell_word(binary,run,trace,mark,value,action,baseline=False):
    raw,shown,start=T["fixture"](R["raw_table"]([(mark,"Stable"),(mark,"Stable")]))
    want=raw.replace("| "+mark+" | Stable |\r\n","|  | Stable |\r\n",1)
    # Original duplicate sibling must remain, exact physical table address.
    with R["c"]("host",binary,run,raw,shown,watching=True,autosave=False,duration=180)as(ui,p,st):
        observe=trace(ui,run,[p]);t("activate",ui,start,1,0,value)
        key(ui,"End" if action=="Backspace" else "Home",cmd=True)
        sel=[len(value.encode())]*2 if action=="Backspace" else [0,0]
        t("selected",ui,start,1,0,sel);screen(ui,run,"before-cell-word")
        key(ui,action,ctrl=True);c("idle",ui);screen(ui,run,"after-cell-word")
        result=classification(ui,p,raw,want);observe("cell_result",dict(classification=result,prior=sel))
        if baseline:
            if result=="pending_locked":
                ui.tap("mode-preview");c("idle",ui);assert pending(ui);ui.tap("live-cell-discard");no_pending(ui)
                t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel)
            return dict(classification=result,original_selection=sel)
        assert result=="accepted_exact",result
        t("cell",ui,start,1,0,"");t("selected",ui,start,1,0,[0,0]);no_pending(ui)
        t("cell_label_contains",ui,start,2,0,value)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"");save(ui,p,want)
        c("mode",ui,"editor",want);screen(ui,run,"cell-exact-undo-redo-source")
        return dict(classification=result,original_selection=sel,undo_redo=True,sibling_unchanged=True)

def main():
    p=argparse.ArgumentParser();p.add_argument("binary",type=Path);p.add_argument("out",type=Path);p.add_argument("--helper-dir",type=Path,required=True)
    p.add_argument("--expected-version",required=True);p.add_argument("--elf-sha",required=True);p.add_argument("--baseline",action="store_true");p.add_argument("--case",action="append")
    a=p.parse_args();a.out.mkdir();assert sha(a.binary.read_bytes())==a.elf_sha
    assert a.expected_version.encode() in a.binary.read_bytes()
    trace=prep(a.helper_dir)
    cases={}
    def m(k,*args,**kw):
        cases[k]=lambda run:main_delete(a.binary,run,trace,*args,baseline=a.baseline,**kw)
    m("word-strike-back","Before\r\n\r\n~~word~~","Before\r\n\r\nword","word","Before\r\n\r\n","Backspace",word=True)
    m("word-bold-forward","**word**\r\n\r\nAfter","word\r\n\r\nAfter","word","\r\n\r\nAfter","Delete",word=True)
    m("word-link","Before\n\n[word](./one.md)","Before\n\nword","word","Before\n\n","Backspace",word=True)
    m("word-task","Before\n\n- [x] ~~word~~","Before\n\nword","word","Before\n\n- [x] ","Backspace",word=True)
    m("drag-plain","Alpha planet tail","Alpha planet tail","planet","Alpha  tail","Delete")
    m("drag-bold-forward","Alpha **word** tail","Alpha word tail","word","Alpha  tail","Delete")
    m("drag-strike-reverse","Alpha ~~word~~ tail","Alpha word tail","word","Alpha  tail","Backspace",reverse=True)
    m("drag-link-cut","Alpha [word](./one.md) tail","Alpha word tail","word","Alpha  tail","Cut")
    m("drag-partial-bold","Alpha **word** tail","Alpha word tail","or","Alpha **wd** tail","Delete")
    m("drag-two-formats","Alpha **word** and *tail* end","Alpha word and tail end","word and tail","Alpha  end","Delete")
    m("drag-nested","**pre _word_ tail**","pre word tail","word","**pre  tail**","Delete",reverse=True)
    m("drag-unicode","Alpha **中👩‍💻** tail","Alpha 中👩‍💻 tail","中👩‍💻","Alpha  tail","Backspace",reverse=True)
    m("drag-inline-code","Alpha `word` tail","Alpha word tail","word","Alpha  tail","Delete")
    m("drag-quote-rich","> Alpha **word** tail","Alpha word tail","word","> Alpha  tail","Delete")
    m("drag-heading-rich","# **word** heading","word heading","word","#  heading","Delete")
    wrapped="中文编辑体验🙂" * 12
    m("drag-wrapped-unicode-rich","Alpha **"+wrapped+"** tail","Alpha "+wrapped+" tail",wrapped,"Alpha  tail","Backspace",reverse=True,size=(620,720),wrapped=True)

    m("drag-across-paragraph","AlphaBeta\r\n\r\nGammaDelta","AlphaBeta\r\n\r\nGammaDelta","Beta\r\n\r\nGamma","AlphaDelta","Delete")
    m("drag-across-list","- AlphaBeta\n- GammaDelta","AlphaBeta\nGammaDelta","Beta\nGamma","- AlphaDelta","Backspace")
    # #172: after #110 / PR #144 a certified selection of the whole visible
    # document is a supported deletion (saved result is BOM only; one Undo
    # restores the exact source and selection). Verify Delete, Backspace and
    # Cut separately instead of the obsolete refusal expectation.
    for whole_action in ("Delete","Backspace","Cut"):
        m("certified-heading-mixed-all-"+whole_action.lower(),"# Heading\n\n**word**","Heading\n\nword","Heading\n\nword","",whole_action,full=True)
    for action in ("Delete","Cut"):
        m("partial-hidden-"+action.lower(),"Alpha **word** tail","Alpha word tail","ha wo","Alp**rd** tail",action)
    # Unlike a partial inline marker, a range that crosses a fence and
    # ends inside the code is not a certified structural deletion.
    code_raw="Before\n\n```md\ncode\n```\n\nTail"
    code_shown="Before\n\ncode\n\nTail"
    m("refuse-partial-code",code_raw,code_shown,"fore\n\nco",code_raw,"Delete",refusal=True)
    cases["narrow-genuine-recovery"]=lambda out:narrow_recovery(a.binary,out,trace,baseline=a.baseline)
    cases["narrow-with-files"]=lambda out:narrow_recovery(a.binary,out,trace,baseline=a.baseline,files=True)
    for label,mark,value,action in [("cell-word-strike","~~word~~","word","Backspace"),("cell-word-bold","**word**","word","Delete"),("cell-word-link","[word](./one.md)","word","Backspace")]:
        cases[label]=lambda out,mark=mark,value=value,action=action:cell_word(a.binary,out,trace,mark,value,action,baseline=a.baseline)
    if a.case:cases={k:cases[k] for k in a.case}
    result=dict(expected_version=a.expected_version,elf_sha256=a.elf_sha,baseline=a.baseline,cases={},failures={})
    for k,fn in cases.items():
        try:result["cases"][k]=fn(a.out/k)
        except Exception as e:result["failures"][k]=dict(error=repr(e),traceback=traceback.format_exc());print("FAIL",k,repr(e),flush=True)
        else:print(k,result["cases"][k]["classification"],flush=True)
        (a.out/"result.json").write_text(json.dumps(result,indent=2,ensure_ascii=False))
    result["complete"]=not result["failures"] and len(result["cases"])==len(cases)
    (a.out/"result.json").write_text(json.dumps(result,indent=2,ensure_ascii=False))
    raise SystemExit(0 if result["complete"] else 1)
if __name__=="__main__":main()
