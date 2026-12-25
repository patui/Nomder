#!/usr/bin/env python3
"""Native standalone Mermaid source-object acceptance, synthetic fixtures only.

A baseline red is an actual visible native Preview figure and rendered glyphs,
with the same document still code/raw (not a figure) in the old Live editor.
An unavailable renderer or failed startup is never accepted as reproduction.
"""
import argparse,contextlib,hashlib,json,runpy,traceback
from pathlib import Path
from collections import Counter
from PIL import Image

G={};HELPERS=None;EOL="\r\n";BOM=b"\xef\xbb\xbf"
def bind(directory):
    global G,HELPERS
    HELPERS=directory
    G=runpy.run_path(str(directory/"verify-live-math.py"))
    G["bind"](directory)
def g(name,*a,**kw):return G[name](*a,**kw)
def c(name,*a,**kw):return g("c",name,*a,**kw)
def node(ui,k):return g("node",ui,k)
def actual(ui,k):return g("actual",ui,k)
def key(ui,k,**kw):return g("key",ui,k,**kw)
def evt(ui,**kw):return g("evt",ui,**kw)
def screen(ui,run,name):return g("screen",ui,run,name)
def start(raw,t,n=0):return g("start",raw,t,n)
def token(body, opener=None, closer=None, eol=EOL):
    f=chr(96)*3
    return eol.join((opener or f+"mermaid",body,closer or f))
def shown(raw,*tokens):return g("shown",raw,*tokens)
def math_pixels(ui,run,name,body,within=None):return g("math_pixels",ui,run,name,body,within)
@contextlib.contextmanager
def host(*a,**kw):
    # Synthetic fixtures only. Preserve complete real failed window evidence
    # before the inspector process exits; debugging must not turn a failed
    # actual assertion into an apparently successful acceptance.
    with g("host",*a,**kw) as bundle:
        try:yield bundle
        except Exception:
            ui,p,st=bundle;run=Path(a[1]);stem="failure-reopen" if kw.get("existing",False) else "failure"
            try:(run/(stem+"-tree.json")).write_text(json.dumps(ui.tree(),ensure_ascii=False,indent=2)+"\n")
            except Exception as capture:print("Failed to obtain diagnostic tree",repr(capture),flush=True)
            try:screen(ui,run,stem+"-window")
            except Exception as capture:print("Failed to obtain diagnostic screenshot",repr(capture),flush=True)
            raise
def save(ui,p,raw):return g("save",ui,p,raw)
def press(ui,name):return g("actual_press",ui,name)

FLOW=EOL.join(("flowchart TD","  A[AlphaStart] --> B[BravoFinish]"))
FLOW2=EOL.join(("flowchart LR","  A[RevisedStart] --> B[RevisedFinish]","  B --> C[UniqueTail]"))
SEQUENCE=EOL.join(("sequenceDiagram","  participant Alice","  participant Bob","  Alice->>Bob: Greeting"))
STATE=EOL.join(("stateDiagram-v2","  [*] --> IdleState","  IdleState --> ActiveState","  ActiveState --> [*]"))
PIE=EOL.join(("pie title ProjectCounts",'  "AlphaCount" : 35','  "BetaCount" : 65'))
CLASS=EOL.join(("classDiagram","  class Animal","  class Bird","  Animal <|-- Bird"))

def figures(ui):
    return [n for n in ui.tree() if n.get("role")=="figure" and n.get("opacity",1)>.5 and n["rect"][2]>10 and n["rect"][3]>10]
def children(ui,n):
    path=n.get("path","")
    assert path
    return [child for child in ui.tree() if child.get("path","").startswith(path+"/") and child.get("opacity",1)>.5]
def actual_label_nodes(ui,fig,labels):
    result={}
    for label in labels:
        matches=[n for n in children(ui,fig) if n.get("text")==label or n.get("label")==label]
        matches=[n for n in matches if n["rect"][2]>1 and n["rect"][3]>1]
        assert matches,("missing rendered label as actual native child",label,[(n.get("key"),n.get("role"),n.get("text"),n.get("label"))for n in children(ui,fig)][:90])
        result[label]=matches[0]["rect"]
    return result
def figure(ui,labels,within=None):
    def find():
        ns=figures(ui)
        if within:
            p=node(ui,within)
            if not p:return None
            x,y,w,h=p["rect"]
            ns=[n for n in ns if y-1<=n["rect"][1] and n["rect"][1]+n["rect"][3]<=y+h+2]
        good=[]
        for f in ns:
            ch=children(ui,f)
            if all(any((n.get("text")==label or n.get("label")==label)and n["rect"][2]>1 and n["rect"][3]>1 for n in ch)for label in labels):good.append(f)
        return good[0] if len(good)==1 else None
    return c("until",find,"actual Mermaid figure missing/ambiguous or labels not individually drawn",seconds=45)
def pixels(ui,run,name,labels,within=None):
    f=figure(ui,labels,within);nodes=actual_label_nodes(ui,f,labels)
    # Crop the real presented figure, not a generated image or its raw syntax.
    # Native child elements scoped to this exact figure prove real glyph identity.
    h=G["bind"].__globals__["H"]["bind"].__globals__["H"]
    im,path=h["image_rect"](ui,run,name,f["rect"])
    bg,ink=h["contrast_points"](im,threshold=35)
    assert len(ink)>100,(name,"actual diagram too little ink",f,len(ink))
    xs,ys=zip(*ink)
    assert len(set(xs))>20 and len(set(ys))>15,(name,"no 2-D real diagram shape",len(set(xs)),len(set(ys)))
    return {"figure_rect":f["rect"],"figure_role":f["role"],"labels":nodes,
            "ink":len(ink),"ink_columns":len(set(xs)),"ink_rows":len(set(ys)),"crop":path.name,"background":bg}

def baseline(binary,run,kind):
    definitions={
      "flowchart":(FLOW,None,None,["AlphaStart","BravoFinish"]),
      "sequence":(SEQUENCE,None,None,["Alice","Bob"]),
      "state":(STATE,None,None,["IdleState","ActiveState"]),
      "pie":(PIE,None,None,["AlphaCount","BetaCount"]),
      "upper-tilde":(FLOW,"~~~~ MERMAID ","~~~~~  ",["AlphaStart","BravoFinish"]),
      "adjacent-controls":(FLOW2,None,None,["RevisedStart","RevisedFinish","UniqueTail"]),
    }
    body,op,cl,labels=definitions[kind];t=token(body,op,cl)
    raw="Before"+EOL*2+t+EOL*2+"After"+EOL
    if kind=="adjacent-controls":
        raw+="\r\n- [ ] Same task\r\n- [ ] Same task\r\n"
    old=raw.replace(t,body,1).replace("- [ ] Same task","Same task")
    with host(binary,run,raw,size=(1160,900))as(ui,p,st):
        c("mode",ui,"preview")
        drawn=pixels(ui,run,"baseline-native-preview",labels)
        c("mode",ui,"live",old);c("idle",ui)
        assert body in c("field",ui)["text"]
        assert not figures(ui) and not any((n.get("key")or"").startswith("live-mermaid-") for n in ui.tree())
        screen(ui,run,"baseline-live-code-no-diagram")
        c("no_write",p,raw,st);key(ui,"z",cmd=True);c("idle",ui);c("no_write",p,raw,st)
        c("history_empty",ui,run,"baseline-no-history");c("no_write",p,raw,st)
        return {"reproduced":"PREVIEW_NATIVE_FIGURE_LIVE_CODE_ONLY","preview":drawn,"live_figures":0,"original_exact":True,"no_history":True}

def fallback_baseline(binary,run):
    body=EOL.join(("unsupportedDiagramType","  unrecognized statement"));t=token(body)
    raw="Before"+EOL*2+t+EOL*2+"After"
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"preview");c("idle",ui)
        assert not figures(ui)
        assert any(n.get("text") and "unsupportedDiagramType" in n["text"] for n in ui.tree()),"real native Preview fallback missing raw source"
        screen(ui,run,"baseline-preview-unsupported-source")
        c("mode",ui,"live",raw.replace(t,body,1));c("no_write",p,raw,st)
        assert not figures(ui);screen(ui,run,"baseline-live-unsupported-code")
        return {"control":"unsupported renderer syntax code fallback in both modes","original_exact":True}

def draft(ui,expected=None):
    n=actual(ui,"live-mermaid-draft-body")
    if expected is not None:
        n=c("until",lambda:node(ui,"live-mermaid-draft-body") if g("lf",(node(ui,"live-mermaid-draft-body")or{}).get("text"))==g("lf",expected) else None,
            "native Mermaid source draft does not show exact content",seconds=15)
    return n
def draft_write(ui,body):
    ui.tap("live-mermaid-draft-body");key(ui,"a",cmd=True)
    if body:evt(ui,type="type",text=body)
    else:key(ui,"Backspace")
    draft(ui,body)
def form(ui,at=None,body=None):
    if at is None:ui.tap("format-mermaid")
    else:press(ui,f"live-mermaid-edit-{at}")
    actual(ui,"live-mermaid-draft-dialog");n=draft(ui,body)
    c("until",lambda:(node(ui,"live-mermaid-draft-body")or{}).get("focused"),"native Mermaid draft initial autofocus absent")
    return n
def closed(ui):c("until",lambda:not node(ui,"live-mermaid-draft-dialog"),"Mermaid draft did not close")
def apply(ui):ui.tap("live-mermaid-draft-submit");closed(ui)
def cancel(ui):ui.tap("live-mermaid-draft-cancel");closed(ui)
def mermaid_pixels(ui,run,name,body_labels,start):
    return pixels(ui,run,name,body_labels,f"live-mermaid-{start}")
def table_helpers():return g("table_helpers")
def task_rows(raw):return g("task_rows",raw)
def task_checked(raw):return g("task_checked",raw)
def raw_body_fallback(ui,at,t):
    n=actual(ui,f"live-mermaid-fallback-source-{at}")
    assert g("lf",n.get("text") or n.get("label"))==g("lf",t),(n,t)
    actual(ui,f"live-mermaid-state-{at}")
    assert not node(ui,f"live-mermaid-picture-{at}")
    return n

def duplicate_edit_reopen(binary,run):
    t=token(FLOW);raw="Before"+EOL*2+t+EOL*2+t+EOL*2+"After"+EOL
    visible=shown(raw,t,t);a=start(raw,t);b=start(raw,t,1);want=raw[:raw.rfind(t)]+raw[raw.rfind(t):].replace(t,token(FLOW2),1)
    old_labels=["AlphaStart","BravoFinish"];new_labels=["RevisedStart","RevisedFinish","UniqueTail"]
    with host(binary,run,raw,size=(1200,980))as(ui,p,st):
        c("mode",ui,"live",visible)
        first=mermaid_pixels(ui,run,"actual-first-duplicate",old_labels,a)
        second=mermaid_pixels(ui,run,"actual-second-duplicate",old_labels,b)
        assert second["figure_rect"][1]>first["figure_rect"][1]+first["figure_rect"][3]
        form(ui,b,FLOW);draft_write(ui,FLOW2);screen(ui,run,"actual-native-diagram-draft")
        c("no_write",p,raw,st);cancel(ui);c("no_write",p,raw,st)
        form(ui,b,FLOW);draft_write(ui,FLOW2);c("no_write",p,raw,st);apply(ui);save(ui,p,want)
        mermaid_pixels(ui,run,"actual-first-unchanged",old_labels,a)
        edited=mermaid_pixels(ui,run,"actual-second-edited",new_labels,b)
        key(ui,"z",cmd=True);save(ui,p,raw);mermaid_pixels(ui,run,"undo-duplicate",old_labels,b)
        key(ui,"z",cmd=True,shift=True);save(ui,p,want);mermaid_pixels(ui,run,"redo-duplicate",new_labels,b)
        c("mode",ui,"editor",want);c("mode",ui,"split",want);c("mode",ui,"preview")
        pixels(ui,run,"actual-preview-after-edit",new_labels);c("mode",ui,"live",visible)
        mermaid_pixels(ui,run,"actual-return-live",new_labels,b);c("exact",p,want)
    with host(binary,run,want,existing=True,size=(1200,980))as(ui,p,st):
        c("mode",ui,"live",visible);mermaid_pixels(ui,run,"actual-reopen-first",old_labels,a);mermaid_pixels(ui,run,"actual-reopen-second",new_labels,b);c("exact",p,want)
    return dict(real_duplicate_identity=True,private_cancel_no_file_change=True,exact_one_undo_redo=True,all_modes_roundtrip=True,actual_reopen=True,edited=edited)

def tilde_eof_and_injection(binary,run):
    opener="~~~~ MERMAID \t";closer="~~~~~  ";raw=token(FLOW,opener,closer);want=token(FLOW2,opener,closer)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live","");mermaid_pixels(ui,run,"actual-tilde-case-preserved",["AlphaStart","BravoFinish"],0)
        key(ui,"Home",cmd=True);c("selected",ui,[0,0]);key(ui,"Enter")
        actual(ui,"live-mermaid-draft-dialog");draft(ui,FLOW)
        draft_write(ui,"flowchart TD\n~~~~~\nunknown");ui.tap("live-mermaid-draft-submit")
        actual(ui,"live-mermaid-draft-error");c("no_write",p,raw,st);cancel(ui)
        form(ui,0,FLOW);apply(ui);c("no_write",p,raw,st)
        c("history_empty",ui,run,"actual-noop-empty-history")
        form(ui,0,FLOW);draft_write(ui,g("lf",FLOW2));apply(ui);save(ui,p,want)
        mermaid_pixels(ui,run,"actual-revised-tilde",["RevisedStart","RevisedFinish","UniqueTail"],0)
        press(ui,"live-mermaid-remove-0");save(ui,p,"");c("display",ui,"");assert not node(ui,"live-mermaid-0")
        key(ui,"z",cmd=True);save(ui,p,want);mermaid_pixels(ui,run,"remove-one-undo",["RevisedStart","RevisedFinish","UniqueTail"],0)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(keyboard_anchor_enter=True,case_fence_crlf_eof_exact=True,injection_refused=True,noop_no_history=True,remove_only_exact_fence=True,one_undo_redo=True)

def failure_and_recovery(binary,run):
    body=EOL.join(("kanban","  private synthetic ignored"));t=token(body)
    raw="Before"+EOL*2+t+EOL*2+"After";at=start(raw,t);visible=shown(raw,t)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible);raw_body_fallback(ui,at,t)
        assert not figures(ui);screen(ui,run,"actual-unsupported-fallback-source")
        form(ui,at,body);draft_write(ui,FLOW);apply(ui);want=raw.replace(t,token(FLOW));save(ui,p,want)
        mermaid_pixels(ui,run,"actual-recovered-native-diagram",["AlphaStart","BravoFinish"],at)
        # New invalid content must never keep the previous real figure or
        # silently rewrite source. Typed error and truthful full raw source.
        no_items=EOL.join(("flowchart TD","  this is not valid"))
        invalid=raw.replace(t,token(no_items))
        form(ui,at,FLOW);draft_write(ui,no_items);apply(ui);save(ui,p,invalid)
        raw_body_fallback(ui,at,token(no_items));assert not figures(ui);screen(ui,run,"actual-ready-to-invalid-fallback")
        key(ui,"z",cmd=True);save(ui,p,want);mermaid_pixels(ui,run,"undo-to-real-scene",["AlphaStart","BravoFinish"],at)
        key(ui,"z",cmd=True);save(ui,p,raw);raw_body_fallback(ui,at,t)
        key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(unsupported_and_no_items_actual_fallback=True,no_stale_ready_figure=True,editable_recovered_scene=True,undo_redo=True)

def toolbar_insert(binary,run):
    raw="Before"+EOL*2+"After"+EOL
    body=g("lf",FLOW);t=token(FLOW);want="Before"+EOL*2+t+EOL*2+"After"+EOL
    default="flowchart TD\n  A[Start] --> B[End]"
    with host(binary,run,raw,size=(1440,900))as(ui,p,st):
        c("mode",ui,"live",raw);ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down");key(ui,"Home")
        form(ui,None,default);draft_write(ui,body);c("no_write",p,raw,st);cancel(ui);c("no_write",p,raw,st)
        c("history_empty",ui,run,"actual-insert-cancel-no-history")
        ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down");key(ui,"Home")
        form(ui,None,default);draft_write(ui,"");ui.tap("live-mermaid-draft-submit");actual(ui,"live-mermaid-draft-error")
        c("no_write",p,raw,st);draft_write(ui,body);apply(ui);save(ui,p,want)
        c("display",ui,shown(want,t));mermaid_pixels(ui,run,"actual-toolbar-native-diagram",["AlphaStart","BravoFinish"],start(want,t))
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(private_toolbar_draft=True,cancel_and_empty_no_write=True,exact_crlf_bom=True,one_undo_redo=True)

def draft_ime(binary,run):
    body=EOL.join(("flowchart TD","  A[中文] --> B[End]"));t=token(body);raw="Before"+EOL*2+t+EOL*2+"After"
    at=start(raw,t);new=body.replace("中文","中候文");want=raw.replace(t,token(new))
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",shown(raw,t));form(ui,at,body)
        ui.tap("live-mermaid-draft-body");key(ui,"Home",cmd=True);key(ui,"Down");key(ui,"Home")
        for _ in range(5):key(ui,"Right")
        n=draft(ui,body);offset=g("nbytes",n["text"][:n["text"].index("中文")+1]);assert n["selection"]==[offset,offset]
        caret=c("until",lambda:(node(ui,"live-mermaid-draft-body")or{}).get("caret"),"actual diagram draft caret absent")
        key(ui,"End",cmd=True);evt(ui,type="tap",x=caret[0],y=caret[1]+caret[3]/2)
        assert draft(ui)["selection"]==[offset,offset]
        evt(ui,type="ime",preedit="候",cursor=[3,3]);draft(ui,new)
        assert actual(ui,"live-mermaid-draft-submit").get("disabled");screen(ui,run,"actual-native-diagram-ime-preedit")
        c("no_write",p,raw,st);evt(ui,type="ime",preedit="");assert draft(ui,body)["selection"]==[offset,offset]
        evt(ui,type="ime",preedit="候",cursor=[3,3]);evt(ui,type="ime",commit="候");draft(ui,new);c("no_write",p,raw,st)
        key(ui,"z",cmd=True);draft(ui,body);c("no_write",p,raw,st);key(ui,"z",cmd=True,shift=True);draft(ui,new)
        apply(ui);save(ui,p,want);mermaid_pixels(ui,run,"actual-committed-cjk-diagram",["中候文","End"],at)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(actual_native_direct_pointer_boundary=True,ime_cancel_commit=True,apply_guard_during_ime=True,draft_undo_private=True,canonical_one_undo_redo=True)

def stale_external(binary,run):
    t=token(FLOW);raw="Before"+EOL*2+t+EOL*2+"After";newer=raw.replace(t,token(FLOW2));at=start(raw,t)
    with host(binary,run,raw,watching=True)as(ui,p,st):
        c("mode",ui,"live",shown(raw,t));form(ui,at,FLOW);draft_write(ui,"flowchart TD\n PrivateAttempt")
        c("no_write",p,raw,st)
        BD=G["bind"].__globals__["H"]["bind"].__globals__["BD"]
        fresh=BD["atomic_replace"](p,newer);actual(ui,"live-mermaid-draft-stale");draft(ui,"flowchart TD\n PrivateAttempt")
        assert actual(ui,"live-mermaid-draft-submit").get("disabled")
        screen(ui,run,"actual-stale-mermaid-draft-external")
        key(ui,"Enter",cmd=True);actual(ui,"live-mermaid-draft-stale");c("no_write",p,newer,fresh)
        cancel(ui);mermaid_pixels(ui,run,"actual-external-new-diagram",["RevisedStart","RevisedFinish","UniqueTail"],at)
        c("exact",p,newer)
        return dict(stale_private_draft_retained=True,new_disk_revision_preserved=True,stale_apply_refused=True)

def protected_clipboard(binary,run):
    t=token(FLOW);raw="Before"+EOL*2+t+EOL*2+"After";visible=shown(raw,t)
    seed=run.parent/(run.name+"-Seed.md");seed.write_bytes(BOM+b"KEEP")
    with host(binary,run,raw,extra=[seed])as(ui,p,st):
        c("seed",ui,seed);c("tap_tab",ui,"Actual.md");c("mode",ui,"live",visible)
        ui.tap("input");key(ui,"a",cmd=True);prior=c("field",ui)["selection"];assert prior[0]!=prior[1]
        # #172: after #148 a certified selection of the complete visible document
        # (Before + whole diagram object + After) is a supported Cut. Copy keeps
        # the source; Cut removes the whole document, puts the complete Markdown
        # (including the hidden object source) on the clipboard, and one Undo/Redo
        # restores/reapplies it exactly. Partial-object guards live elsewhere.
        key(ui,"c",cmd=True);c("selected",ui,prior);c("no_write",p,raw,st)
        key(ui,"x",cmd=True);c("idle",ui)
        c("display",ui,"");c("selected",ui,[0,0]);assert not node(ui,"live-pending")
        save(ui,p,"")
        screen(ui,run,"actual-complete-diagram-cut-emptied-document")
        c("tap_tab",ui,seed.name);c("mode",ui,"editor","KEEP")
        ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True);c("idle",ui)
        pasted=c("field",ui)["text"]
        assert pasted.replace("\r\n","\n")==("KEEP"+raw).replace("\r\n","\n"),("clipboard did not retain complete Markdown",pasted)
        key(ui,"z",cmd=True);c("display",ui,"KEEP");save(ui,seed,"KEEP")
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live","")
        key(ui,"z",cmd=True);c("display",ui,visible);c("selected",ui,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);c("display",ui,"");c("selected",ui,[0,0]);save(ui,p,"")
        return dict(complete_document_cut_accepted=True,clipboard_kept_complete_markdown=pasted,one_undo_redo=True)

def visible_hit(ui,k,attempts=28):
    """Scroll to the actual currently presented target; never click stale/offscreen keys."""
    for _ in range(attempts):
        n=node(ui,k);v=actual(ui,"live-viewport")
        vx,vy,vw,vh=v["rect"]
        if n:
            x,y,w,h=n["rect"]
            if vx<x+w/2<vx+vw and vy<y+h/2<vy+vh:return n
            dy=-285 if y+h/2>=vy+vh else 285
        else:dy=-285
        evt(ui,type="wheel",x=vx+vw*.75,y=vy+vh*.65,dy=dy,precise=True);c("idle",ui)
    raise AssertionError(("target never reached in actual visible viewport",k,node(ui,k)))

def dark_narrow_zoom(binary,run):
    t=token(FLOW);raw=t+EOL*2+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    vis=shown(raw,t).replace("- [ ] Same task","Same task");labels=["AlphaStart","BravoFinish"]
    with host(binary,run,raw,size=(1110,930),scale=1.5)as(ui,p,st):
        c("mode",ui,"live",vis)
        z=runpy.run_path(str(HELPERS/"verify-live-cell-entry.py"));z["actual_theme"].__globals__["H"]=G["bind"].__globals__["H"]
        luma=z["actual_theme"](ui,run,"dark",vis)
        a=mermaid_pixels(ui,run,"actual-dark-native-diagram",labels,0)
        vp=actual(ui,"live-viewport")["rect"];x,y,w,h=vp
        evt(ui,type="wheel",x=x+10,y=y+12,dy=120,precise=False,ctrl=True)
        c("until",lambda:node(ui,"zoom-indicator-label"),"actual zoom indicator absent",seconds=4)
        def resized():
            f=figure(ui,labels,"live-mermaid-0")
            return f if actual_label_nodes(ui,f,labels)[labels[0]][2]>a["labels"][labels[0]][2]+2 else None
        c("until",resized,"native diagram dimensions did not change after actual zoom",seconds=45)
        b=mermaid_pixels(ui,run,"actual-dark-zoomed-diagram",labels,0)
        ack=ui.rpc("window.resize",{"width":620,"height":900,"awaitFrame":True},timeout=25);assert ack.get("presented");ui.size=(620,900)
        small=mermaid_pixels(ui,run,"actual-dark-narrow-native-diagram",labels,0)
        target=f"live-task-{task_rows(raw)[1]}";visible_hit(ui,target);press(ui,target);save(ui,p,task_checked(raw))
        key(ui,"z",cmd=True);save(ui,p,raw);screen(ui,run,"actual-dark-narrow-undo-owner")
        return dict(actual_dark_luma=luma,zoom_before=a,zoom_after=b,narrow=small,correct_second_task_and_undo=True)

def first_presented_reflow(binary,run):
    old=EOL.join(("flowchart LR","A[AlphaStart] --> B[BravoFinish]"))
    new=EOL.join(("flowchart TD","A[AlphaStart] --> B[BravoFinish]","B --> C[ThirdNode]","C --> D[LastNode]"))
    t=token(old);newtoken=token(new);raw=t+EOL*2+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    want=raw.replace(t,newtoken,1);vis=shown(raw,t).replace("- [ ] Same task","Same task");oldrows=task_rows(raw);newrows=task_rows(want);assert oldrows!=newrows
    with host(binary,run,raw,size=(1060,960),scale=1.5)as(ui,p,st):
        c("mode",ui,"live",vis);a=mermaid_pixels(ui,run,"actual-short-scene",["AlphaStart","BravoFinish"],0)
        for r in oldrows:actual(ui,f"live-task-{r}")
        form(ui,0,old);draft_write(ui,new);c("no_write",p,raw,st);ui.tap("live-mermaid-draft-submit")
        samples=[]
        for _ in range(18):
            ns=ui.tree()
            if any(n.get("key")=="live-mermaid-draft-dialog"and n.get("opacity",1)>.5 for n in ns):continue
            box=next((n for n in ns if n.get("key")=="live-mermaid-0" and n.get("opacity",1)>.5),None)
            tasks=[n for n in ns if (n.get("key")or"").startswith("live-task-")and n.get("opacity",1)>.5]
            if box:
                bottom=box["rect"][1]+box["rect"][3]
                for n in tasks:
                    assert n["key"]in {f"live-task-{r}"for r in newrows},("stale physical task row",n,newrows)
                    assert n["rect"][1]>=bottom-2,("first presented row overlaps real diagram",box,n)
                samples.append(dict(diagram_bottom=bottom,task_keys=[n["key"]for n in tasks],task_y=[n["rect"][1]for n in tasks]))
        assert samples, "no active post-submit layout observed"
        closed(ui);save(ui,p,want);c("display",ui,vis)
        b=mermaid_pixels(ui,run,"actual-taller-scene",["AlphaStart","BravoFinish","ThirdNode","LastNode"],0)
        assert b["figure_rect"][3]>a["figure_rect"][3]+30
        k=f"live-task-{newrows[1]}";visible_hit(ui,k);press(ui,k);save(ui,p,task_checked(want))
        key(ui,"z",cmd=True);save(ui,p,want);key(ui,"z",cmd=True);save(ui,p,raw)
        mermaid_pixels(ui,run,"actual-short-scene-after-undo",["AlphaStart","BravoFinish"],0)
        key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(actual_first_presented_layouts=samples,before=a,after=b,true_task_hit_after_reflow=True,canonical_undo_redo=True)

def adjacent_table_child_ime(binary,run):
    t=token(FLOW);f=g("formula",r"\frac{1}{2}")
    table="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | Same |"+EOL
    image="![Asset](assets/a.png)";code=EOL.join((chr(96)*3+"rust","let x = 1;",chr(96)*3))
    raw=t+EOL*2+table+EOL+f+EOL*2+image+EOL*2+code+EOL*2+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    visible=shown(raw,t,f,image).replace(table,EOL,1).replace(code,"let x = 1;",1).replace("- [ ] Same task","Same task")
    at=0;T=table_helpers()
    with host(binary,run,raw,size=(1160,980),assets=True)as(ui,p,st):
        c("mode",ui,"live",visible);mermaid_pixels(ui,run,"actual-native-mermaid-before-array",["AlphaStart","BravoFinish"],0)
        k=start(raw,table);T["grid"](ui,k,2,2)
        T["activate"](ui,k,1,0,"中文");key(ui,"Home",cmd=True);key(ui,"Right");T["selected"](ui,k,1,0,[3,3])
        evt(ui,type="ime",preedit="候",cursor=[3,3]);T["cell"](ui,k,1,0,"中候文");c("no_write",p,raw,st)
        press(ui,"live-mermaid-edit-0");c("idle",ui)
        assert not node(ui,"live-mermaid-draft-dialog"),"stale diagram callback survived child IME"
        child=raw.replace("中文","中候文",1);save(ui,p,child)
        form(ui,0,FLOW);draft_write(ui,FLOW2);apply(ui);want=child.replace(t,token(FLOW2),1);save(ui,p,want)
        mermaid_pixels(ui,run,"actual-after-child-commit",["RevisedStart","RevisedFinish","UniqueTail"],0)
        T["grid"](ui,start(want,table.replace("中文","中候文")),2,2)
        math_pixels(ui,run,"actual-peer-formula",r"\frac{1}{2}",f"live-math-{start(want,f)}")
        visible_hit(ui,f"live-image-picture-{start(want,image)}")
        actual(ui,f"live-image-picture-{start(want,image)}")
        assert "let x = 1;" in c("field",ui)["text"]
        target=f"live-task-{task_rows(want)[1]}";visible_hit(ui,target);press(ui,target);save(ui,p,task_checked(want))
        key(ui,"z",cmd=True);save(ui,p,want);key(ui,"z",cmd=True);save(ui,p,child);key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(child_ime_commit_only=True,old_diagram_callback_refused=True,table_image_math_code_task_coexistence=True,three_independent_undos=True)

def outer_ime_guard(binary,run):
    t=token(FLOW);raw="中文"+EOL*2+t+EOL*2+"After";vis=shown(raw,t);at=start(raw,t)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",vis);mermaid_pixels(ui,run,"actual-diagram-before-outer-ime",["AlphaStart","BravoFinish"],at)
        ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Right");c("selected",ui,[3,3]);evt(ui,type="ime",preedit="候",cursor=[3,3])
        c("display",ui,vis.replace("中文","中候文",1));c("no_write",p,raw,st)
        press(ui,f"live-mermaid-edit-{at}");c("idle",ui)
        assert not node(ui,"live-mermaid-draft-dialog"),"obsolete document revision escaped outer composition"
        child=raw.replace("中文","中候文",1);save(ui,p,child)
        newat=start(child,t);form(ui,newat,FLOW);draft_write(ui,FLOW2);apply(ui)
        want=child.replace(t,token(FLOW2),1);save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,child);key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(outer_ime_and_first_click_transaction_guard=True,fresh_click_accepts=True,exact_independent_undo=True)

def hidden_source_escape(binary,run):
    t=token(FLOW);raw="Before"+EOL*2+t+EOL*2+"After";vis=shown(raw,t);at=start(raw,t);nt=token(FLOW2);want=raw.replace(t,nt)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",vis)
        settings=runpy.run_path(str(HELPERS/"verify-live-table-structure.py"));settings["c"].__globals__["H"]=G["bind"].__globals__["H"]
        ui.tap("more");ui.tap("settings");actual(ui,"settings-content");settings["settings_click"](ui,"source",False)
        pref=run/"host/state/view-modes-v1";expected=b"nomder-view-modes-v1 source=0 live=1 split=1 preview=1\n"
        c("until",lambda:pref.is_file() and pref.read_bytes()==expected,"Source preference still enabled")
        ui.tap("settings-back");c("until",lambda:not node(ui,"settings-back")and not node(ui,"mode-editor"),"normal Source entry still present")
        form(ui,at,FLOW);draft_write(ui,FLOW2);apply(ui);save(ui,p,want)
        press(ui,f"live-mermaid-source-{at}");c("display",ui,want);assert node(ui,"mode-editor")
        c("selected",ui,[at,at+g("nbytes",nt)]);key(ui,"z",cmd=True);c("display",ui,raw);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);c("display",ui,want);save(ui,p,want)
        c("mode",ui,"live",vis);c("until",lambda:not node(ui,"mode-editor"),"temporary Source escape leaked preference")
        assert pref.read_bytes()==expected;mermaid_pixels(ui,run,"actual-safe-hidden-source-return",["RevisedStart","RevisedFinish","UniqueTail"],at)
        return dict(exact_source_selection_and_hidden_preference=True,undo_redo_through_source=True)

def long_scroll(binary,run):
    t=token(FLOW);raw="".join(f"Paragraph {i:02d}"+EOL*2 for i in range(30))+t+EOL*2+"After"+EOL
    vis=shown(raw,t);at=start(raw,t)
    with host(binary,run,raw,size=(1050,680))as(ui,p,st):
        c("mode",ui,"live",vis);visible_hit(ui,f"live-mermaid-edit-{at}")
        form(ui,at,FLOW);draft_write(ui,FLOW2);c("no_write",p,raw,st);apply(ui)
        want=raw.replace(t,token(FLOW2));save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(real_long_scroll_then_pointer=True,exact_bytes_and_undo_redo=True)

def multi_document(binary,run):
    t=token(FLOW);raw=t+EOL;other=run.parent/(run.name+"-Sibling.md");other.write_bytes(BOM+raw.encode())
    with host(binary,run,raw,extra=[other])as(ui,p,st):
        c("mode",ui,"live",EOL);mermaid_pixels(ui,run,"actual-first-document-native",["AlphaStart","BravoFinish"],0)
        c("tap_tab",ui,other.name);c("mode",ui,"live",EOL);mermaid_pixels(ui,run,"actual-sibling-native",["AlphaStart","BravoFinish"],0)
        form(ui,0,FLOW);draft_write(ui,FLOW2);apply(ui);want=token(FLOW2)+EOL;save(ui,other,want)
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live",EOL);mermaid_pixels(ui,run,"actual-first-document-unchanged",["AlphaStart","BravoFinish"],0);c("no_write",p,raw,st)
        c("tap_tab",ui,other.name);c("mode",ui,"live",EOL);mermaid_pixels(ui,run,"actual-sibling-new-scene",["RevisedStart","RevisedFinish","UniqueTail"],0);c("exact",other,want)
        return dict(same_source_offsets_distinct_documents=True,first_file_stamp_unchanged=True)

def native_family(binary,run,name):
    body,labels={
        "sequence":(SEQUENCE,["Alice","Bob","Greeting"]),
        "state":(STATE,["IdleState","ActiveState"]),
        "pie":(PIE,["AlphaCount","BetaCount"]),
        "class":(CLASS,["Animal","Bird"]),
    }[name];t=token(body);raw=t+EOL*2+"After"+EOL
    with host(binary,run,raw,size=(1120,960))as(ui,p,st):
        c("mode",ui,"live",shown(raw,t));drawn=mermaid_pixels(ui,run,"actual-native-"+name,labels,0)
        form(ui,0,body);cancel(ui);c("no_write",p,raw,st);c("mode",ui,"preview");p2=pixels(ui,run,"actual-preview-"+name,labels)
        # History returns to the prior actual mode. The shared Live helper
        # assumes an editor input on return, incorrectly failing Preview.
        BD=G["bind"].__globals__["H"]["bind"].__globals__["BD"]
        tab=BD["actual_tab"](ui,"Actual.md");evt(ui,type="tap",button="secondary",key=tab)
        actual(ui,"tab-local-history");ui.tap("tab-local-history");actual(ui,"history-sidebar")
        c("until",lambda:any(n.get("text")=="No matching versions" for n in ui.tree()),"Preview history unexpectedly contains snapshots")
        assert not any((n.get("key")or"").startswith("history-item-") for n in ui.tree())
        screen(ui,run,"no-writes-or-history");ui.tap("history-back")
        c("until",lambda:not node(ui,"history-sidebar") and not node(ui,"input"),"History did not return to Preview")
        restored=pixels(ui,run,"actual-restored-preview-"+name,labels);c("no_write",p,raw,st)
        return dict(native=drawn,preview=p2,restored_preview=restored,no_history=True,explicit_edit_available=True)

def unproved_raw(binary,run,kind):
    # Noncertified source may be raw (attrs/nested/unclosed/limit). Do not
    # infer an object from the language label or let generic changes erase it.
    raw={
        "attributes":token(FLOW,chr(96)*3+"mermaid {#x}"),
        "unclosed":chr(96)*3+"mermaid"+EOL+FLOW,
        "nested":EOL.join("> "+line for line in token(FLOW).split(EOL)),
        "empty-fence":chr(96)*3+"mermaid"+EOL+chr(96)*3,
        "oversized":token("flowchart TD"+EOL+"%%"+"x"*65536),
    }[kind]
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",raw);c("idle",ui)
        assert not any((n.get("key")or"").startswith("live-mermaid-") for n in ui.tree())
        assert not figures(ui);field=c("field",ui);assert g("lf",raw)==g("lf",field["text"]),("noncertified raw source was hidden",kind,field["text"][:180])
        c("no_write",p,raw,st);c("mode",ui,"editor",raw);c("exact",p,raw)
        return dict(raw_source_retained=True,bytes=g("nbytes",raw),no_invented_native_diagram=True)

def native_limit(binary,run,kind):
    # Fixed Rune defaults: 40 sequence participants, bounded parser depth.
    body={
        "layout":EOL.join(["graph LR"]+[f"N{i} --> N{(i*7+1)%130} & N{(i*13+5)%130}" for i in range(130)]),
        "item":EOL.join(["sequenceDiagram"]+[f" participant P{i}" for i in range(41)]),
        "depth":EOL.join(["graph TD"]+["subgraph s"]*80+["A"]+["end"]*80),
        "empty":EOL.join(("flowchart TD","  %% only a comment","  title Empty")),
    }[kind];t=token(body)
    with host(binary,run,t,size=(1120,940))as(ui,p,st):
        c("mode",ui,"live","");raw_body_fallback(ui,0,t);assert not figures(ui)
        status=actual(ui,"live-mermaid-state-0").get("text")
        expect={"item":"Mermaid diagram exceeds the item limit.","depth":"Mermaid nesting exceeds the limit.","layout":"Mermaid layout exceeds the complexity limit.","empty":"No drawable Mermaid items were recognized."}[kind]
        assert status==expect,(kind,status,expect)
        screen(ui,run,"actual-render-limit-"+kind);form(ui,0,body);cancel(ui)
        c("no_write",p,t,st);c("mode",ui,"editor",t);c("exact",p,t)
        return dict(explicit_renderer_error=kind,exact_raw_source=True,private_edit_cancel=True)

def wide_scene(binary,run):
    from PIL import ImageChops
    labels=[f"Participant{i:02d}" for i in range(14)]
    body=EOL.join(["sequenceDiagram"]+[f"  participant {k}" for k in labels]+[f"  {labels[0]}->>{labels[-1]}: RightMostMessage"])
    t=token(body);raw=t+EOL*2+"After"+EOL
    with host(binary,run,raw,size=(620,900),scale=1.5)as(ui,p,st):
        c("mode",ui,"live",shown(raw,t))
        f=figure(ui,labels,"live-mermaid-0");v=actual(ui,"live-mermaid-scroll-0")["rect"];x,y,w,h=v;before=f["rect"]
        assert before[2]>w+100,(f,v)
        b=run/"actual-wide-before.png";c("screenshot",ui,b);samples=[]
        for _ in range(28):
            evt(ui,type="wheel",x=x+w*.65,y=y+h*.5,dx=-600,dy=0,precise=True);c("idle",ui)
            rect=figure(ui,labels,"live-mermaid-0")["rect"];samples.append(rect)
            if rect[0]+rect[2]<=x+w+3:break
        after=samples[-1];assert after[0]<before[0]-100 and abs(after[1]-before[1])<1 and abs(after[2]-before[2])<1,(before,after,v,samples)
        assert after[0]+after[2]<=x+w+3,(after,v)
        last=actual_label_nodes(ui,figure(ui,labels,"live-mermaid-0"),[labels[-1]])[labels[-1]]
        assert x<=last[0] and last[0]+last[2]<=x+w+2,(last,v)
        a=run/"actual-wide-right-edge.png";c("screenshot",ui,a)
        im0,im1=Image.open(b).convert("RGB"),Image.open(a).convert("RGB");sx=im0.width/620;sy=im0.height/900
        crop=(int(x*sx),int(y*sy),int((x+w)*sx),int((y+h)*sy))
        diff=ImageChops.difference(im0.crop(crop),im1.crop(crop));changed=sum(max(p)>35 for p in diff.getdata());assert changed>150,changed
        c("no_write",p,raw,st);form(ui,0,body);cancel(ui);c("no_write",p,raw,st)
        return dict(actual_scroll_before=before,after=after,viewport=v,scroll_samples=samples,rightmost_real_label=last,changed_pixel_count=changed,source_unchanged=True)


def rich_grid_structure_between_duplicate_diagrams(binary,run):
    t=token(FLOW);table="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | **same** |"+EOL
    raw=t+EOL*2+table+EOL+t+EOL*2+"After"+EOL;visible=shown(raw,t,t).replace(table,EOL,1)
    at=start(raw,table);T=table_helpers()
    H=G["bind"].__globals__["H"];stmod=runpy.run_path(str(HELPERS/"verify-live-table-structure.py"))
    stmod["c"].__globals__["H"]=H;stmod["t"].__globals__["T"]=T
    labels=["AlphaStart","BravoFinish"]
    with host(binary,run,raw,size=(1240,1080))as(ui,p,st):
        c("mode",ui,"live",visible);mermaid_pixels(ui,run,"original-first-native",labels,0)
        T["grid"](ui,at,2,2);T["activate"](ui,at,1,1,"same")
        prior=T["select_all"](ui,at,1,1,"same",True);assert prior==[4,0]
        key(ui,"Delete");T["cell"](ui,at,1,1,"");T["selected"](ui,at,1,1,[0,0]);T["ensure_no_pending"](ui)
        removed=raw.replace("**same**","",1);c("no_write",p,raw,st);save(ui,p,removed)
        second=start(removed,t,1);mermaid_pixels(ui,run,"actual-after-rich-delete-second-native",labels,second)
        key(ui,"z",cmd=True);T["cell"](ui,at,1,1,"same");T["selected"](ui,at,1,1,prior);save(ui,p,raw)
        stmod["open_menu"](ui,"footer",at,1,1);screen(ui,run,"actual-table-menu-between-native-diagrams");stmod["choose"](ui,"append-row")
        newtable=table+"| | |"+EOL;want=raw.replace(table,newtable,1)
        T["cell"](ui,at,2,0,"");T["selected"](ui,at,2,0,[0,0]);T["grid"](ui,at,3,2);c("display",ui,visible);save(ui,p,want)
        second=start(want,t,1);mermaid_pixels(ui,run,"actual-first-after-structure",labels,0)
        mermaid_pixels(ui,run,"actual-second-after-structure",labels,second)
        visible_hit(ui,f"live-mermaid-edit-{second}");form(ui,second,FLOW);draft_write(ui,FLOW2);apply(ui)
        final=want[:want.rfind(t)]+want[want.rfind(t):].replace(t,token(FLOW2),1);save(ui,p,final)
        key(ui,"z",cmd=True);save(ui,p,want);key(ui,"z",cmd=True);T["grid"](ui,at,2,2);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);T["grid"](ui,at,3,2);save(ui,p,want)
        key(ui,"z",cmd=True,shift=True);save(ui,p,final)
        c("mode",ui,"editor",final);c("exact",p,final)
        return dict(rich_reverse_delete_one_undo=True,appended_row_canonical_undo=True,second_diagram_edited_only=True,exact_undo_redo_order=True)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path);parser.add_argument("output",type=Path)
    parser.add_argument("--helpers",type=Path,default=Path(__file__).parent)
    parser.add_argument("--expected-version",required=True);parser.add_argument("--baseline",action="store_true");parser.add_argument("--case",action="append")
    a=parser.parse_args();bind(a.helpers.resolve());a.output.mkdir()
    plan={k:(lambda b,r,k=k:baseline(b,r,k))for k in ("flowchart","sequence","state","pie","upper-tilde","adjacent-controls")}
    plan["unsupported-control"]=fallback_baseline
    if not a.baseline:
        plan={"D01-duplicate-native-edit-reopen":duplicate_edit_reopen,
              "D02-tilde-eof-fence-injection":tilde_eof_and_injection,
              "D03-failure-recovery":failure_and_recovery,"D04-toolbar-insert":toolbar_insert,
              "D05-draft-ime":draft_ime,"D06-stale-external":stale_external,
              "D07-protected-clipboard":protected_clipboard,"D08-dark-narrow-zoom":dark_narrow_zoom,
              "D09-first-presented-reflow":first_presented_reflow,
              "D10-adjacent-table-child-ime":adjacent_table_child_ime,"D11-outer-ime":outer_ime_guard,
              "D12-hidden-source":hidden_source_escape,"D13-long-scroll":long_scroll,"D14-multi-document":multi_document,
              "D15-wide-scene-real-scroll":wide_scene,"D19-rich-grid-structure-between-diagrams":rich_grid_structure_between_duplicate_diagrams}
        for name in ("sequence","state","pie","class"):plan["D16-native-"+name]=lambda b,r,n=name:native_family(b,r,n)
        for kind in ("attributes","unclosed","nested","empty-fence","oversized"):plan["D17-unproved-"+kind]=lambda b,r,k=kind:unproved_raw(b,r,k)
        for kind in ("item","depth","layout","empty"):plan["D18-render-limit-"+kind]=lambda b,r,k=kind:native_limit(b,r,k)
    cases={};failures={}
    for name in a.case or plan:
        try:
            cases[name]=plan[name](a.binary.resolve(),a.output/name)
            print(name, ("BASELINE RED reproduced" if name!="unsupported-control" else "CONTROL PASS") if a.baseline else "PASS",flush=True)
        except Exception as error:failures[name]=repr(error);traceback.print_exc()
    logs=list(a.output.rglob("nomder-app.log"))
    if not logs or not all(a.expected_version in p.read_text(errors="ignore")for p in logs):failures["build_version"]="actual startup version mismatch"
    el=hashlib.sha256(a.binary.read_bytes()).hexdigest()
    result=dict(binary_sha256=el,baseline_complete=a.baseline and len(cases)==len(plan)and not failures,complete_acceptance=not a.baseline and len(cases)==len(plan) and not failures,cases=cases,failures=failures)
    (a.output/"result.json").write_text(json.dumps(result,indent=2)+"\n")
    if failures:raise SystemExit(1)
if __name__=="__main__":main()
