#!/usr/bin/env python3
"""Actual native W3c2 formula acceptance; synthetic formulas only.

Baseline is an actual Preview math bitmap with contrasted pixels and the same
formula still plain source or native code text in Live Edit. A failed startup
or unavailable math worker is not a baseline reproduction.
"""
import argparse, contextlib, hashlib, json, runpy, traceback
from collections import Counter
from pathlib import Path
from PIL import Image

BOM=b"\xef\xbb\xbf"; EOL="\r\n"; H={}; HELPERS=None

def bind(directory):
    global H,HELPERS
    HELPERS=directory
    H=runpy.run_path(str(directory/"verify-live-code.py"))
    H["bind"].__globals__["HELPER_DIR"]=directory
    H["bind"](directory)
def c(name,*args,**kw):return H[name](*args,**kw)
def node(ui,k):return c("node",ui,k)
def actual(ui,k):return c("actual_node",ui,k)
def key(ui,k,**kw):return c("key",ui,k,**kw)
def evt(ui,**kw):return c("event",ui,**kw)
def screen(ui,run,name):return c("screenshot",ui,run/(name+".png"))
def lf(raw):return (raw or "").replace("\r\n","\n")
def normalized(raw):return lf(raw).strip()
def nbytes(raw):return len(raw.encode("utf-8"))
def start(raw,token,occurrence=0):
    a=-1
    for _ in range(occurrence+1):a=raw.index(token,a+1)
    return nbytes(raw[:a])

@contextlib.contextmanager
def host(binary,run,raw,*,extra=(),watching=False,size=(1120,860),scale=1,theme="light",existing=False,state=None,assets=False):
    if not existing:
        run.mkdir(parents=True)
        (run/"Actual.md").write_bytes(BOM+raw.encode())
        if assets:
            (run/"assets").mkdir()
            Image.new("RGB",(144,96),(88,61,194)).save(run/"assets/a.png")
    p=run/"Actual.md";stamp=c("stamp",p)
    Inspector=H["bind"].__globals__["H"]["Inspector"]
    with Inspector(binary,run/("reopen-host" if existing else "host"),[p,*extra],watching=watching,autosave=False,
        size=size,scale=scale,theme=theme,duration=300,state=state) as ui:
        ui.rpc("hello",timeout=45)
        if extra:c("tap_tab",ui,"Actual.md")
        yield ui,p,stamp

def math_nodes(ui):
    return [n for n in ui.tree() if n.get("key")=="math" and n.get("role") in ("img","image") and n.get("opacity",1)>.5
        and n["rect"][2]>8 and n["rect"][3]>8]
def math_node(ui,formula,within=None):
    def find():
        ns=[n for n in math_nodes(ui) if normalized(n.get("label"))==normalized(formula)]
        if within is not None:
            x,y,w,h=actual(ui,within)["rect"]
            ns=[n for n in ns if y<=n["rect"][1]+1 and n["rect"][1]+n["rect"][3]<=y+h+1]
        return ns[0] if len(ns)==1 else None
    return c("until",find,"actual rendered formula bitmap missing/ambiguous",seconds=40)
def math_pixels(ui,run,name,formula,within=None):
    n=math_node(ui,formula,within)
    g=H["bind"].__globals__["H"]
    im,path=g["image_rect"](ui,run,name,n["rect"])
    bg,points=g["contrast_points"](im,threshold=45)
    assert len(points)>=24,(name,"insufficient actual formula ink",len(points),n)
    xs,ys=zip(*points); columns=len(set(xs)); rows=len(set(ys))
    assert columns>=6 and rows>=6,(name,"formula pixels lack two-dimensional glyph ink",columns,rows)
    counts=Counter(y for x,y in points)
    return dict(rect=n["rect"],role=n["role"],ink=len(points),ink_columns=columns,ink_rows=rows,max_row_ink=max(counts.values()),background=bg,crop=path.name)

def baseline(binary,run,kind):
    body,opener,closer= {
        "dollar-multi":(r"\frac{1}{2}+\sqrt{x}","$$","$$"),
        "dollar-line":(r"\frac{3}{4}+y^2","$$","$$"),
        "fence-math":(r"\frac{5}{6}+\sum_{i=1}^{n}i",chr(96)*3+"math",chr(96)*3),
        "fence-latex":(r"\frac{7}{8}+z^3","~~~~ LATEX","~~~~~"),
        "display-operators":(EOL.join((r"\frac{1}{2}","+ y","- z","= t")),"$$","$$"),
    }[kind]
    token=opener+body+closer if kind=="dollar-line" else EOL.join((opener,body,closer))
    raw="Before"+EOL*2+token+EOL*2+"After"+EOL
    # Old W3a treats fenced math as native code body, not actual formula pixels.
    old=raw.replace(token,body) if kind.startswith("fence-") else raw
    with host(binary,run,raw) as (ui,p,stamp):
        c("mode",ui,"preview")
        pixels=math_pixels(ui,run,"baseline-preview",body)
        if kind=="display-operators":
            # The old parser can misclassify TeX line-leading operators as
            # Markdown roots. Record actual visible text and require the real
            # formula raster to be absent, rather than guessing old glyph text.
            ui.tap("mode-live");shown=c("field",ui)["text"];c("idle",ui)
            assert r"\frac{1}{2}" in shown and "y" in shown and "z" in shown and "t" in shown and "$$" in shown
        else:
            c("mode",ui,"live",old);c("idle",ui);shown=c("field",ui)["text"]
            assert body in shown
        assert not math_nodes(ui) and not any((n.get("key")or"").startswith("live-math-") for n in ui.tree())
        screen(ui,run,"baseline-live-unrendered")
        c("no_write",p,raw,stamp);key(ui,"z",cmd=True);c("idle",ui);c("no_write",p,raw,stamp)
        c("history_empty",ui,run,"baseline-no-history");c("no_write",p,raw,stamp)
        return dict(baseline_gap="PREVIEW_ACTUAL_MATH_LIVE_UNRENDERED",style="native code body" if kind.startswith("fence-") else "verbatim Markdown",preview=pixels,live_math_nodes=0,live_visible=shown,original_exact=True,no_history=True)

def formula(body,opener="$$",closer="$$",eol=EOL,same_line=False):
    return opener+body+closer if same_line else eol.join((opener,body,closer))
def shown(raw,*tokens):
    for token in tokens:raw=raw.replace(token,"",1)
    return raw
def draft(ui,expected=None):
    n=actual(ui,"live-math-draft-body")
    if expected is not None:
        n=c("until",lambda:node(ui,"live-math-draft-body") if lf((node(ui,"live-math-draft-body")or{}).get("text"))==lf(expected) else None,
            "native formula draft text mismatch",seconds=10)
    return n
def draft_write(ui,body):
    ui.tap("live-math-draft-body");key(ui,"a",cmd=True)
    if body:evt(ui,type="type",text=body)
    else:key(ui,"Backspace")
    draft(ui,body)
def actual_press(ui,key_name):
    n=actual(ui,key_name);x,y,w,h=n["rect"]
    v=actual(ui,"live-viewport");vx,vy,vw,vh=v["rect"]
    point=[x+w/2,y+h/2]
    assert vx<point[0]<vx+vw and vy<point[1]<vy+vh,(key_name,n,v)
    evt(ui,type="tap",x=point[0],y=point[1])
    return point
def form(ui,at=None,body=None):
    if at is None:ui.tap("format-math")
    else:actual_press(ui,f"live-math-edit-{at}")
    actual(ui,"live-math-draft-dialog");n=draft(ui,body)
    c("until",lambda:(node(ui,"live-math-draft-body")or{}).get("focused"),"native draft did not receive initial autofocus")
    return n
def closed(ui):c("until",lambda:not node(ui,"live-math-draft-dialog"),"formula draft did not close")
def apply(ui):ui.tap("live-math-draft-submit");closed(ui)
def cancel(ui):ui.tap("live-math-draft-cancel");closed(ui)
def save(ui,p,raw):c("save",ui,p,raw)
def task_rows(raw,label="Same task"):
    return [j for j,line in enumerate(raw.splitlines())if line.startswith("- [ ] "+label) or line.startswith("- [x] "+label)]
def task_checked(raw,label="Same task"):
    needle="- [ ] "+label;i=raw.rfind(needle);assert i>=0
    return raw[:i]+raw[i:].replace(needle,"- [x] "+label,1)

def duplicate_edit(binary,run):
    body=r"\frac{1}{2}+\sqrt{x}";new=r"\frac{3}{4}+y^2";token=formula(body)
    raw="Before"+EOL*2+token+EOL*2+token+EOL*2+"After"+EOL
    visible=shown(raw,token,token);a=start(raw,token);b=start(raw,token,1)
    want=raw[:raw.rfind(token)]+raw[raw.rfind(token):].replace(token,formula(new),1)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible)
        first=math_pixels(ui,run,"first-duplicate",body,f"live-math-{a}");second=math_pixels(ui,run,"second-duplicate",body,f"live-math-{b}")
        assert second["rect"][1]>first["rect"][1]+first["rect"][3]
        # Actual first pointer press into a real formula editing modal, not
        # a second content model. Cancel led to zero file/history change.
        form(ui,b,body);draft_write(ui,r"\frac{9}{10}");screen(ui,run,"actual-cancel-draft")
        c("no_write",p,raw,st);cancel(ui);c("no_write",p,raw,st)
        form(ui,b,body);draft_write(ui,new);c("no_write",p,raw,st);apply(ui)
        save(ui,p,want);math_pixels(ui,run,"first-unchanged",body,f"live-math-{a}")
        edited=math_pixels(ui,run,"second-edited",new,f"live-math-{b}")
        key(ui,"z",cmd=True);save(ui,p,raw);math_pixels(ui,run,"one-undo",body,f"live-math-{b}")
        key(ui,"z",cmd=True,shift=True);save(ui,p,want);math_pixels(ui,run,"one-redo",new,f"live-math-{b}")
        c("mode",ui,"editor",want);c("mode",ui,"split",want);c("mode",ui,"preview")
        math_pixels(ui,run,"actual-preview-after-edit",new);c("mode",ui,"live",visible)
        math_pixels(ui,run,"actual-roundtrip",new,f"live-math-{b}")
        c("exact",p,want)
    with host(binary,run,want,existing=True)as(ui,p,st):
        c("mode",ui,"live",visible);math_pixels(ui,run,"actual-reopen-original-object",body,f"live-math-{a}")
        math_pixels(ui,run,"actual-reopen-edited-object",new,f"live-math-{b}");c("exact",p,want)
    return dict(duplicate_identity=True,first_pointer_native_draft=True,original_no_write_before_apply=True,one_undo_redo=True,mode_roundtrip=True,reopen=True,actual_edited_pixels=edited)

def single_line_eof(binary,run):
    body=r"\frac{1}{2}";new=r"\frac{3}{5}";raw=formula(body,same_line=True)
    want=formula(new,same_line=True)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live","");math_pixels(ui,run,"single-row-before",body,"live-math-0")
        key(ui,"Home",cmd=True);c("selected",ui,[0,0]);key(ui,"Enter")
        actual(ui,"live-math-draft-dialog");draft(ui,body);draft_write(ui,"x\ny");ui.tap("live-math-draft-submit")
        actual(ui,"live-math-draft-error");draft(ui,"x\ny");c("no_write",p,raw,st)
        cancel(ui);form(ui,0,body);apply(ui);c("no_write",p,raw,st)
        c("history_empty",ui,run,"actual-noop-no-history");c("no_write",p,raw,st)
        form(ui,0,body);draft_write(ui,new);apply(ui);save(ui,p,want)
        math_pixels(ui,run,"single-row-edited",new,"live-math-0")
        actual_press(ui,"live-math-remove-0");save(ui,p,"");c("display",ui,"");assert not node(ui,"live-math-0")
        key(ui,"z",cmd=True);save(ui,p,want);math_pixels(ui,run,"remove-one-undo",new,"live-math-0")
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(keyboard_anchor_enter=True,invalid_newline_refused=True,noop_no_history=True,formula_only_eof_remove=True,one_undo_redo=True)

def operator_reflow(binary,run):
    body=EOL.join((r"\frac{1}{2}","- y","= z"))
    new=EOL.join((r"\frac{\frac{1}{2}}{\frac{3}{4}}","+ x","- y","= z"))
    token=formula(body);newtoken=formula(new)
    raw="Before"+EOL*2+token+EOL*2+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    want=raw.replace(token,newtoken);visible=shown(raw,token).replace("- [ ] Same task","Same task")
    at=start(raw,token);old_rows=task_rows(raw);new_rows=task_rows(want);assert old_rows!=new_rows
    with host(binary,run,raw,size=(1000,930),scale=1.5)as(ui,p,st):
        c("mode",ui,"live",visible);before=math_pixels(ui,run,"actual-operator-lines",body,f"live-math-{at}")
        for r in old_rows:actual(ui,f"live-task-{r}")
        form(ui,at,body);draft_write(ui,lf(new));c("no_write",p,raw,st)
        ui.tap("live-math-draft-submit")
        samples=[]
        # Observe first presented new object/row layouts, not only idle.
        for _ in range(16):
            ns=ui.tree()
            if any(n.get("key")=="live-math-draft-dialog"and n.get("opacity",1)>.5 for n in ns):continue
            host_rect=next((n["rect"]for n in ns if n.get("key")==f"live-math-{at}"and n.get("opacity",1)>.5),None)
            tasks=[n for n in ns if (n.get("key")or"").startswith("live-task-")and n.get("opacity",1)>.5]
            if host_rect:
                bottom=host_rect[1]+host_rect[3]
                for n in tasks:
                    assert n["key"]in {f"live-task-{r}"for r in new_rows},("stale physical task owner",n,new_rows)
                    assert n["rect"][1]>=bottom-2,("first presented row overlaps formula",host_rect,n)
                samples.append(dict(formula_bottom=bottom,task_keys=[n["key"]for n in tasks],task_y=[n["rect"][1]for n in tasks]))
        assert samples
        closed(ui);save(ui,p,want);c("display",ui,visible)
        after=math_pixels(ui,run,"actual-new-tall-operator-formula",new,f"live-math-{at}")
        for r in new_rows:actual(ui,f"live-task-{r}")
        actual_press(ui,f"live-task-{new_rows[1]}");checked=task_checked(want);save(ui,p,checked)
        screen(ui,run,"actual-second-task-owner")
        key(ui,"z",cmd=True);save(ui,p,want);key(ui,"z",cmd=True);save(ui,p,raw)
        math_pixels(ui,run,"actual-operator-undo",body,f"live-math-{at}")
        key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(operator_line_native=True,adjacent_same_marker_tasks=True,first_presented_frames=samples,old_formula=before,new_formula=after,exact_task_owner_and_undo=True)

def fence_edit_and_injection(binary,run):
    body=r"\frac{1}{2}";open_fence="~~~~ LATEX \t";close_fence="~~~~~  "
    token=formula(body,open_fence,close_fence);first=formula(r"\sqrt{x}",chr(96)*3+"math",chr(96)*3)
    raw=first+EOL*2+token+EOL*2+"After"+EOL;visible=shown(raw,first,token)
    at=start(raw,token);want=raw.replace(token,formula(body+EOL+"+ y",open_fence,close_fence))
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible);math_pixels(ui,run,"backtick-math",r"\sqrt{x}","live-math-0")
        math_pixels(ui,run,"tilde-latex",body,f"live-math-{at}")
        form(ui,at,body);draft_write(ui,"a\n~~~~~\nb");ui.tap("live-math-draft-submit");actual(ui,"live-math-draft-error")
        c("no_write",p,raw,st);cancel(ui)
        form(ui,at,body);ui.tap("live-math-draft-body");key(ui,"End",cmd=True);key(ui,"Enter");evt(ui,type="type",text="+ y")
        draft(ui,body+"\n+ y");c("no_write",p,raw,st);apply(ui);save(ui,p,want)
        math_pixels(ui,run,"fence-edited-newline",body+EOL+"+ y",f"live-math-{at}")
        c("mode",ui,"editor",want);c("mode",ui,"live",visible)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(fence_case_width_trivia_exact=True,real_return_multiline=True,injected_close_refused=True,one_undo_redo=True)

def toolbar_insert(binary,run):
    raw="Before"+EOL*2+"After"+EOL;body=r"\frac{1}{2}"+"\n= x"
    token=formula(lf(body).replace("\n",EOL))
    want="Before"+EOL*2+token+EOL*2+"After"+EOL
    with host(binary,run,raw,size=(1440,850))as(ui,p,st):
        c("mode",ui,"live",raw);ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down");key(ui,"Home")
        form(ui,None,"x^2");draft_write(ui,body);c("no_write",p,raw,st);cancel(ui);c("no_write",p,raw,st)
        c("history_empty",ui,run,"insert-cancel-no-history")
        ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down");key(ui,"Home")
        form(ui,None,"x^2");draft_write(ui,body);c("no_write",p,raw,st);apply(ui);save(ui,p,want)
        c("display",ui,shown(want,token));at=start(want,token)
        math_pixels(ui,run,"toolbar-actual-insert",body,f"live-math-{at}")
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(toolbar_private_cancel_no_history=True,formula_native_on_insert=True,exact_crlf_bom=True,one_undo_redo=True)

def draft_ime(binary,run):
    body="x^2";token=formula(body);raw="Before"+EOL*2+token+EOL*2+"After"
    at=start(raw,token);visible=shown(raw,token);new="xβ^2";want=raw.replace(token,formula(new))
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible);form(ui,at,body)
        ui.tap("live-math-draft-body");key(ui,"Home",cmd=True);key(ui,"Right")
        assert draft(ui)["selection"]==[1,1]
        caret=c("until",lambda:(node(ui,"live-math-draft-body")or{}).get("caret"),"actual draft caret missing")
        key(ui,"End",cmd=True);evt(ui,type="tap",x=caret[0],y=caret[1]+caret[3]/2)
        assert draft(ui)["selection"]==[1,1],"native draft direct pointer must address actual glyph boundary"
        evt(ui,type="ime",preedit="候",cursor=[3,3]);draft(ui,"x候^2")
        assert actual(ui,"live-math-draft-submit").get("disabled"),"composition must not be applied"
        screen(ui,run,"actual-native-formula-preedit");c("no_write",p,raw,st)
        evt(ui,type="ime",preedit="");assert draft(ui,body)["selection"]==[1,1]
        evt(ui,type="ime",preedit="β",cursor=[2,2]);evt(ui,type="ime",commit="β");draft(ui,new);c("no_write",p,raw,st)
        key(ui,"z",cmd=True);draft(ui,body);c("no_write",p,raw,st)
        key(ui,"z",cmd=True,shift=True);draft(ui,new);apply(ui);save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        math_pixels(ui,run,"actual-ime-committed-formula",new,f"live-math-{at}")
        return dict(native_ime_preedit_cancel_commit=True,apply_blocked_during_preedit=True,draft_undo_is_private=True,canonical_one_undo_redo=True)

def stale_external(binary,run):
    body=r"\frac{1}{2}";token=formula(body);raw="Before"+EOL*2+token+EOL*2+"After"
    newer=raw.replace("1}{2","3}{4");at=start(raw,token)
    with host(binary,run,raw,watching=True)as(ui,p,st):
        c("mode",ui,"live",shown(raw,token));form(ui,at,body);draft_write(ui,"Private TeX")
        c("no_write",p,raw,st)
        fresh=H["bind"].__globals__["BD"]["atomic_replace"](p,newer)
        actual(ui,"live-math-draft-stale");draft(ui,"Private TeX")
        assert actual(ui,"live-math-draft-submit").get("disabled")
        screen(ui,run,"actual-external-stale-private-formula")
        key(ui,"Enter",cmd=True);actual(ui,"live-math-draft-stale");c("no_write",p,newer,fresh)
        cancel(ui);math_pixels(ui,run,"actual-external-new-formula",r"\frac{3}{4}",f"live-math-{at}")
        c("exact",p,newer)
        return dict(stale_private_draft_retained=True,external_new_revision_kept=True,source_overwrite_refused=True)

def protected_clipboard(binary,run):
    token=formula(r"\frac{1}{2}");raw="Before"+EOL*2+token+EOL*2+"After";visible=shown(raw,token)
    seed=run.parent/(run.name+"-Seed.md");seed.write_bytes(BOM+b"KEEP")
    with host(binary,run,raw,extra=[seed])as(ui,p,st):
        c("seed",ui,seed);c("tap_tab",ui,"Actual.md");c("mode",ui,"live",visible)
        ui.tap("input");key(ui,"a",cmd=True);prior=c("field",ui)["selection"];assert prior[0]!=prior[1]
        # #172: after #148 a certified selection of the complete visible document
        # (Before + whole formula object + After) is a supported Cut. Copy keeps
        # the source; Cut removes the whole document, puts the complete Markdown
        # (including the hidden object source) on the clipboard, and one Undo/Redo
        # restores/reapplies it exactly. Partial-object guards live elsewhere.
        key(ui,"c",cmd=True);c("selected",ui,prior);c("no_write",p,raw,st)
        key(ui,"x",cmd=True);c("idle",ui)
        c("display",ui,"");c("selected",ui,[0,0]);assert not node(ui,"live-pending")
        save(ui,p,"")
        screen(ui,run,"actual-complete-formula-cut-emptied-document")
        c("tap_tab",ui,seed.name);c("mode",ui,"editor","KEEP")
        ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True);c("idle",ui)
        pasted=c("field",ui)["text"]
        assert pasted.replace("\r\n","\n")==("KEEP"+raw).replace("\r\n","\n"),("clipboard did not retain complete Markdown",pasted)
        key(ui,"z",cmd=True);c("display",ui,"KEEP");save(ui,seed,"KEEP")
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live","")
        key(ui,"z",cmd=True);c("display",ui,visible);c("selected",ui,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);c("display",ui,"");c("selected",ui,[0,0]);save(ui,p,"")
        return dict(complete_document_cut_accepted=True,clipboard_kept_complete_markdown=pasted,one_undo_redo=True)

def unsupported_and_failed(binary,run):
    mixed="Before $x^2$ after"+EOL*2+"Before $$x^2$$ after"+EOL*2+"> $$x^2$$"+EOL*2+r"\[x^2\]"+EOL*2
    token=formula(r"\notARealCommand{",chr(96)*3+"math",chr(96)*3);raw=mixed+token+EOL
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",shown(raw,token));at=start(raw,token);actual(ui,"live-source-hint");actual(ui,f"live-math-{at}")
        # Public renderer only exposes a native image when a raster resolves.
        # Invalid TeX's source fallback must actually be visible; no fake bitmap.
        c("until",lambda:any(n.get("text") and r"\notARealCommand{" in n["text"] for n in ui.tree() if n.get("key")!="input"),"Rune raw TeX fallback not visible")
        c("idle",ui);assert not math_nodes(ui);screen(ui,run,"actual-invalid-tex-and-raw-inline")
        assert len([n for n in ui.tree() if (n.get("key")or"").startswith("live-math-actions-")])==1
        form(ui,at,r"\notARealCommand{");draft_write(ui,r"\sqrt{x}");apply(ui)
        want=raw.replace(r"\notARealCommand{",r"\sqrt{x}");save(ui,p,want);math_pixels(ui,run,"actual-corrected-formula",r"\sqrt{x}",f"live-math-{at}")
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(mixed_inline_nested_bracket_raw=True,invalid_tex_visible_renderer_fallback=True,corrected_actual_raster=True,one_undo_redo=True)

def oversized_raw(binary,run):
    raw="$$"+("x+"*8193)+"$$"+EOL
    with host(binary,run,raw,size=(850,640))as(ui,p,st):
        c("mode",ui,"live",raw);actual(ui,"live-source-hint")
        assert not math_nodes(ui) and not node(ui,"live-math-0")
        screen(ui,run,"actual-oversized-source-fallback");c("no_write",p,raw,st)
        return dict(oversized_exact_raw=True,no_false_native_formula=True)

def hidden_source_escape(binary,run):
    body=r"\frac{1}{2}";token=formula(body);raw="Before"+EOL*2+token+EOL*2+"After";at=start(raw,token);visible=shown(raw,token)
    new=r"\frac{5}{6}";want=raw.replace(token,formula(new))
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible)
        settings=runpy.run_path(str(HELPERS/"verify-live-table-structure.py"));settings["c"].__globals__["H"]=H
        ui.tap("more");ui.tap("settings");actual(ui,"settings-content");settings["settings_click"](ui,"source",False)
        pref=run/"host/state/view-modes-v1";expected=b"nomder-view-modes-v1 source=0 live=1 split=1 preview=1\n"
        c("until",lambda:pref.is_file() and pref.read_bytes()==expected,"Source preference still enabled")
        ui.tap("settings-back");c("until",lambda:not node(ui,"settings-back")and not node(ui,"mode-editor"),"normal Source entry still present")
        form(ui,at,body);draft_write(ui,new);apply(ui);save(ui,p,want)
        actual_press(ui,f"live-math-source-{at}");c("display",ui,want);assert node(ui,"mode-editor")
        c("selected",ui,[at,at+nbytes(formula(new))])
        key(ui,"z",cmd=True);c("display",ui,raw);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);c("display",ui,want);save(ui,p,want)
        c("mode",ui,"live",visible);c("until",lambda:not node(ui,"mode-editor"),"temporary Source escape leaked into preference")
        assert pref.read_bytes()==expected;math_pixels(ui,run,"actual-hidden-source-return",new,f"live-math-{at}")
        return dict(hidden_source_escape_exact_span=True,unchanged_mode_preference=True,undo_redo_through_source=True)

def dark_narrow_zoom(binary,run):
    body=r"\frac{1}{2}+x^2"
    wide="+".join([r"\frac{\sqrt{x^2+1}}{y^2+3}"]*12)
    token=formula(body);other=formula(wide)
    raw=token+EOL*2+other+EOL*2+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    visible=shown(raw,token,other).replace("- [ ] Same task","Same task");at=start(raw,other)
    with host(binary,run,raw,size=(1120,930),scale=1.5)as(ui,p,st):
        c("mode",ui,"live",visible)
        z=runpy.run_path(str(HELPERS/"verify-live-cell-entry.py"));z["actual_theme"].__globals__["H"]=H
        luma=z["actual_theme"](ui,run,"dark",visible)
        before=math_pixels(ui,run,"actual-dark-formula-size",body,"live-math-0")
        x,y,w,h=actual(ui,"live-viewport")["rect"]
        evt(ui,type="wheel",x=x+10,y=y+12,dy=120,precise=False,ctrl=True)
        c("until",lambda:node(ui,"zoom-indicator-label"),"actual Live zoom indicator absent",seconds=3)
        c("until",lambda:abs(math_node(ui,body,"live-math-0")["rect"][2]-before["rect"][2])>max(2,before["rect"][2]*.025),"actual formula raster size did not follow zoom",seconds=40)
        after=math_pixels(ui,run,"actual-zoomed-raster",body,"live-math-0")
        ack=ui.rpc("window.resize",{"width":620,"height":900,"awaitFrame":True},timeout=25);assert ack.get("presented");ui.size=(620,900)
        large=math_pixels(ui,run,"actual-narrow-wide-formula",wide,f"live-math-{at}")
        vp=actual(ui,f"live-math-presentation-{at}")["rect"]
        assert large["rect"][2]>vp[2]+4,(large,vp)
        # Original field and task ownership remain correct on narrow zoom.
        for r in task_rows(raw):actual(ui,f"live-task-{r}")
        actual_press(ui,f"live-task-{task_rows(raw)[1]}");checked=task_checked(raw);save(ui,p,checked)
        key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(real_dark_luma=luma,actual_math_zoom_before=before["rect"],actual_math_zoom_after=after["rect"],native_wide_formula_scroll=True,real_narrow_task_owner=True)

def table_helpers():
    T=runpy.run_path(str(HELPERS/"verify-live-table.py"));T["call"].__globals__["H"]=H
    return T

def adjacent_table_child_ime(binary,run):
    body=r"\frac{1}{2}";token=formula(body);new=r"\frac{3}{4}"
    table="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | Same |"+EOL
    image="![Asset](assets/a.png)"
    raw=token+EOL*2+table+EOL+image+EOL*2+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    visible=shown(raw,token,image).replace(table,EOL,1).replace("- [ ] Same task","Same task")
    at=0;t=start(raw,table);im=start(raw,image);T=table_helpers()
    with host(binary,run,raw,size=(1100,980),assets=True)as(ui,p,st):
        c("mode",ui,"live",visible);math_pixels(ui,run,"actual-formula-next-to-table",body,"live-math-0")
        actual(ui,f"live-image-picture-{im}")
        T["grid"](ui,t,2,2);T["activate"](ui,t,1,0,"中文");key(ui,"Home",cmd=True);key(ui,"Right")
        T["selected"](ui,t,1,0,[3,3]);evt(ui,type="ime",preedit="候",cursor=[3,3]);T["cell"](ui,t,1,0,"中候文")
        c("no_write",p,raw,st)
        # Rune's legal pointer focus transition commits child IME, and the
        # retired formula callback cannot then write from the old certificate.
        actual_press(ui,"live-math-edit-0");c("idle",ui)
        assert not node(ui,"live-math-draft-dialog"),"stale formula callback survived child composition"
        child=raw.replace("中文","中候文",1);save(ui,p,child)
        im2=start(child,image);actual(ui,f"live-image-picture-{im2}")
        form(ui,at,body);draft_write(ui,new);c("exact",p,child);apply(ui)
        want=child.replace(token,formula(new),1);save(ui,p,want)
        after_t=start(want,table.replace("中文","中候文"))
        T["grid"](ui,after_t,2,2);math_pixels(ui,run,"actual-formula-child-commit-then-edit",new,"live-math-0")
        actual(ui,f"live-image-picture-{start(want,image)}")
        actual_press(ui,f"live-task-{task_rows(want)[1]}");checked=task_checked(want);save(ui,p,checked)
        key(ui,"z",cmd=True);save(ui,p,want);key(ui,"z",cmd=True);save(ui,p,child);key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(child_ime_legitimate_commit_only=True,old_formula_callback_refused=True,table_image_task_exact_identity=True,three_independent_undo_steps=True)

def outer_ime_guard(binary,run):
    body=r"\sqrt{x}";token=formula(body)
    raw="中文"+EOL*2+token+EOL*2+"After";visible=shown(raw,token);at=start(raw,token)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible);math_pixels(ui,run,"outer-preedit-original",body,f"live-math-{at}")
        ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Right");c("selected",ui,[3,3])
        evt(ui,type="ime",preedit="候",cursor=[3,3]);c("display",ui,visible.replace("中文","中候文",1));c("no_write",p,raw,st)
        actual_press(ui,f"live-math-edit-{at}");c("idle",ui)
        assert not node(ui,"live-math-draft-dialog"),"old formula target cannot act across parent composition"
        child=raw.replace("中文","中候文",1);save(ui,p,child)
        newat=start(child,token);form(ui,newat,body);draft_write(ui,"x^2");apply(ui)
        want=child.replace(token,formula("x^2"));save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,child);key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(real_outer_ime_then_pointer_commit=True,old_formula_revision_rejected=True,fresh_formula_click=True,undo_steps=True)

def long_scroll(binary,run):
    body=r"\frac{1}{2}";token=formula(body)
    prefix="".join(f"Paragraph {i:02d}"+EOL*2 for i in range(30))
    raw=prefix+token+EOL*2+"After"+EOL;visible=shown(raw,token);at=start(raw,token)
    with host(binary,run,raw,size=(1050,680))as(ui,p,st):
        c("mode",ui,"live",visible)
        def hit():
            n=node(ui,f"live-math-edit-{at}");v=node(ui,"live-viewport")
            if not n or not v:return None
            x,y,w,h=n["rect"];vx,vy,vw,vh=v["rect"]
            return n if vx<x+w/2<vx+vw and vy<y+h/2<vy+vh else None
        for _ in range(18):
            if hit():break
            x,y,w,h=actual(ui,"live-viewport")["rect"];evt(ui,type="wheel",x=x+w/2,y=y+h*.65,dy=-350,precise=True);c("idle",ui)
        assert hit(),"deep formula editor never scrolled into actual hit region"
        form(ui,at,body);draft_write(ui,r"\frac{3}{4}");c("no_write",p,raw,st);apply(ui)
        want=raw.replace(token,formula(r"\frac{3}{4}"));save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(long_document_scrolled_native_hit=True,exact_source_edit=True,undo_redo=True)

def multi_document(binary,run):
    body=r"\sqrt{x}";token=formula(body);raw=token+EOL
    other=run.parent/(run.name+"-Sibling.md");other.write_bytes(BOM+raw.encode())
    with host(binary,run,raw,extra=[other])as(ui,p,st):
        c("mode",ui,"live",EOL);math_pixels(ui,run,"first-document-formula",body,"live-math-0")
        c("tap_tab",ui,other.name);c("mode",ui,"live",EOL);math_pixels(ui,run,"second-document-formula",body,"live-math-0")
        form(ui,0,body);draft_write(ui,r"\sqrt{y}");apply(ui);want=formula(r"\sqrt{y}")+EOL;save(ui,other,want)
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live",EOL);math_pixels(ui,run,"actual-first-document-still-math",body,"live-math-0");c("no_write",p,raw,st)
        c("tap_tab",ui,other.name);c("mode",ui,"live",EOL);math_pixels(ui,run,"actual-second-document-edited",r"\sqrt{y}","live-math-0");c("exact",other,want)
        return dict(doc_scoped_formula_identity=True,one_document_unchanged=True)


def rich_grid_structure_with_duplicate_math(binary,run):
    """Prior rich-cell and structural controls must stay real after math masking."""
    body=r"\frac{1}{2}"; token=formula(body)
    table="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | **same** |"+EOL
    raw=token+EOL*2+table+EOL+token+EOL*2+"After"+EOL
    visible=shown(raw,token,token).replace(table,EOL,1)
    at=start(raw,table); t=table_helpers()
    stmod=runpy.run_path(str(HELPERS/"verify-live-table-structure.py"))
    stmod["c"].__globals__["H"]=H;stmod["t"].__globals__["T"]=t
    with host(binary,run,raw,size=(1220,1000))as(ui,p,st):
        c("mode",ui,"live",visible)
        math_pixels(ui,run,"original-first-math",body,"live-math-0")
        math_pixels(ui,run,"original-second-math",body,f"live-math-{start(raw,token,1)}")
        t["grid"](ui,at,2,2);t["activate"](ui,at,1,1,"same")
        prior=t["select_all"](ui,at,1,1,"same",True);assert prior==[4,0]
        key(ui,"Delete");t["cell"](ui,at,1,1,"");t["selected"](ui,at,1,1,[0,0]);t["ensure_no_pending"](ui)
        removed=raw.replace("**same**","",1);c("no_write",p,raw,st);save(ui,p,removed)
        math_pixels(ui,run,"after-rich-delete-second-math",body,f"live-math-{start(removed,token,1)}")
        key(ui,"z",cmd=True);t["cell"](ui,at,1,1,"same");t["selected"](ui,at,1,1,prior);save(ui,p,raw)
        stmod["open_menu"](ui,"footer",at,1,1);screen(ui,run,"actual-structure-menu-between-math")
        stmod["choose"](ui,"append-row")
        after_table=table+"| | |"+EOL
        want=raw.replace(table,after_table,1);t["cell"](ui,at,2,0,"");t["selected"](ui,at,2,0,[0,0]);t["grid"](ui,at,3,2)
        c("display",ui,visible);save(ui,p,want)
        math_pixels(ui,run,"after-row-first-math",body,"live-math-0")
        math_pixels(ui,run,"after-row-second-math",body,f"live-math-{start(want,token,1)}")
        screen(ui,run,"actual-append-row-between-duplicates")
        key(ui,"z",cmd=True);t["grid"](ui,at,2,2);t["cell"](ui,at,1,1,"same");t["selected"](ui,at,1,1,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t["grid"](ui,at,3,2);t["cell"](ui,at,2,0,"");save(ui,p,want)
        c("mode",ui,"editor",want);c("exact",p,want);c("mode",ui,"live",visible);t["grid"](ui,at,3,2)
        return dict(real_rich_reverse_delete_one_undo=True,real_append_row_one_undo_redo=True,duplicate_formula_identity_preserved=True,exact_source_switch=True)

def formula_internal_fake_table(binary,run):
    """Never mount a table inside a formula, even if Tex looks like Markdown."""
    internal=EOL.join(("| I | J |","| --- | --- |","| X | Y |"))
    fenced=formula(internal)
    exterior="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | Same |"+EOL
    raw=fenced+EOL*2+exterior+EOL+"After"; at=start(raw,exterior)
    visible=shown(raw,fenced).replace(exterior,EOL,1);t=table_helpers()
    with host(binary,run,raw,size=(1050,900))as(ui,p,st):
        c("mode",ui,"live",visible);actual(ui,"live-math-0");t["grid"](ui,at,2,2)
        keys=[n["key"] for n in ui.tree() if (n.get("key")or"").startswith("live-table-") and n.get("role")=="table"]
        assert keys==[f"live-table-{at}"],keys
        screen(ui,run,"actual-only-exterior-table")
        t["activate"](ui,at,1,0,"中文");key(ui,"End",cmd=True);evt(ui,type="type",text="Q")
        t["cell"](ui,at,1,0,"中文Q");want=raw.replace("| 中文 |","| 中文Q |",1);save(ui,p,want)
        c("mode",ui,"editor",want);c("exact",p,want)
        key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(only_actual_exterior_table=True,unchanged_hidden_fake_table=True,external_table_edit_one_undo=True)

def unproved_math_never_lends_table_witness(binary,run):
    """A known formula cannot authorize unrelated unproved transformed math."""
    body=r"\sqrt{x}";token=formula(body)
    unsupported=EOL.join((r"\[","x",r"\]"))
    exterior="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | Same |"+EOL
    raw=token+EOL*2+unsupported+EOL*2+exterior+EOL+"After"
    with host(binary,run,raw,size=(1050,900))as(ui,p,st):
        c("mode",ui,"live",shown(raw,token));math_pixels(ui,run,"actual-certified-formula-only",body,"live-math-0")
        actual(ui,"live-source-hint");assert not any(n.get("role")=="table" for n in ui.tree())
        screen(ui,run,"actual-unproved-context-raw-table");c("no_write",p,raw,st)
        c("mode",ui,"editor",raw);c("exact",p,raw);c("mode",ui,"live",shown(raw,token))
        c("history_empty",ui,run,"actual-unproved-context-no-history");c("no_write",p,raw,st)
        return dict(unproved_context_not_authorized=True,raw_table_preserved=True,no_history=True)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path);parser.add_argument("output",type=Path)
    parser.add_argument("--helper-dir","--helpers",dest="helpers",type=Path,default=Path(__file__).parent)
    parser.add_argument("--expected-version",required=True);parser.add_argument("--baseline",action="store_true");parser.add_argument("--case",action="append")
    a=parser.parse_args();bind(a.helpers.resolve());a.output.mkdir()
    plan={k:(lambda b,r,k=k:baseline(b,r,k)) for k in ("dollar-multi","dollar-line","fence-math","fence-latex","display-operators")} if a.baseline else {
        "M01-duplicate-edit-reopen":duplicate_edit,"M02-single-line-eof":single_line_eof,
        "M03-operator-reflow":operator_reflow,"M04-fence-edit-injection":fence_edit_and_injection,
        "M05-toolbar-insert":toolbar_insert,"M06-draft-ime":draft_ime,"M07-stale-external":stale_external,
        "M08-protected-clipboard":protected_clipboard,"M09-unsupported-failed":unsupported_and_failed,
        "M10-oversized-raw":oversized_raw,"M11-hidden-source-escape":hidden_source_escape,
        "M12-dark-narrow-zoom":dark_narrow_zoom,"M13-table-child-ime":adjacent_table_child_ime,
        "M14-outer-ime":outer_ime_guard,"M15-long-scroll":long_scroll,"M16-multiple-documents":multi_document,
        "M17-rich-grid-duplicate-math":rich_grid_structure_with_duplicate_math,
        "M18-fake-table-inside-math":formula_internal_fake_table,
        "M19-unproved-math-table":unproved_math_never_lends_table_witness,
    }
    cases={};failures={}
    for name in a.case or plan:
        try:cases[name]=plan[name](a.binary.resolve(),a.output/name);print(name,"BASELINE RED reproduced" if a.baseline else "PASS",flush=True)
        except Exception as error:failures[name]=repr(error);traceback.print_exc()
    logs=list(a.output.rglob("nomder-app.log"))
    if not logs or not all(a.expected_version in l.read_text(errors="ignore")for l in logs):failures["build_version"]="actual startup version mismatch"
    result=dict(binary_sha256=hashlib.sha256(a.binary.read_bytes()).hexdigest(),baseline_complete=a.baseline and len(cases)==len(plan)and not failures,complete_acceptance=not a.baseline and len(cases)==len(plan)and not failures,cases=cases,failures=failures)
    (a.output/"result.json").write_text(json.dumps(result,indent=2)+"\n")
    if failures:raise SystemExit(1)
if __name__=="__main__":main()
