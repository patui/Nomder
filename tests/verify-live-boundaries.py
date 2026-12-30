#!/usr/bin/env python3
"""W2b native structural boundary replay: exact source/selection/clipboard safety.

Use a fresh isolated output directory and the exact Linux tooling Release ELF.
--baseline records observed positive-contract failures on the W2a baseline;
it does not turn a setup failure, crash, or a real success into evidence of red.
This script uses synthetic files only and invokes real user-facing controls.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import runpy
import time

BOM=b"\xef\xbb\xbf"
SCREEN=(1120,860)
H={}
BASELINE=False
HELPER_DIR=None

PARA="Before中\r\n\r\nAfter文\r\n\r\nTail unchanged\r\n"
PARA_JOIN="Before中After文\r\n\r\nTail unchanged\r\n"
ORDERED="009) 前👩‍💻\r\n010) 重复文\r\n011) 重复文\r\n"
ORDERED_JOIN="009) 前👩‍💻重复文\r\n011) 重复文\r\n"
ORDERED_VIEW="前👩‍💻\r\n重复文\r\n重复文\r\n"
ORDERED_JOIN_VIEW="前👩‍💻重复文\r\n重复文\r\n"
CUT="- AlphaBeta\r\n- GammaDelta\r\n- GammaDelta\r\n"
CUT_JOIN="- AlphaDelta\r\n- GammaDelta\r\n"
CUT_VIEW="AlphaBeta\r\nGammaDelta\r\nGammaDelta\r\n"
CUT_JOIN_VIEW="AlphaDelta\r\nGammaDelta\r\n"
CUT_CLIPBOARD="Beta\r\nGamma"
INDENT=(
    "009) Parent\r\n\r\n"
    "010) [X] Alpha\r\n"
    "     - Descendant\r\n"
    "011) [ ] Beta  \r\n"
    "012) [ ] Beta  \r\n"
)
INDENTED=(
    "009) Parent\r\n\r\n"
    "     010) [X] Alpha\r\n"
    "          - Descendant\r\n"
    "     011) [ ] Beta  \r\n"
    "012) [ ] Beta  \r\n"
)
INDENT_VIEW="Parent\r\n\r\nAlpha\r\nDescendant\r\nBeta  \r\nBeta  \r\n"


def bind(directory):
    global H
    H=runpy.run_path(str(directory/"verify-live-structures.py"))
    H["bind"](directory)
    H.update({k:H["bind"].__globals__[k] for k in ("Inspector","node","until","key","screenshot")})


def field(ui): return H["field"](ui)
def display(ui,expected): return H["display"](ui,expected)
def selected(ui,expected): return H["selected"](ui,expected)
def mode(ui,name,expected=None): return H["mode"](ui,name,expected)
def event(ui,**kw): return H["event"](ui,**kw)
def idle(ui): return H["idle"](ui)
def stamp(path): return H["stamp"](path)
def node(ui,k): return H["node"](ui,k)
def key(ui,k,**mods): return H["key"](ui,k,**mods)
def until(fn,msg,seconds=12): return H["until"](fn,msg,seconds=seconds)
def screenshot(ui,p): return H["screenshot"](ui,p)
def offset(ui,needle,inside=0,occurrence=0): return H["visible_offset"](ui,needle,inside=inside,occurrence=occurrence)
def walk(ui,target): return H["walk"](ui,target)
def pointer(ui,target): return H["click_boundary"](ui,target)
def directed(ui,a,b,*,pointer_first=True): return H["directional"](ui,a,b,pointer=pointer_first)
def exact(path,raw): H["exact"](path,{"bom":True},raw)
def save(ui,path,raw): H["save"](ui,path,{"bom":True,"id":"W2b"},raw)
def no_pending(ui): H["no_pending"](ui)
def no_raw(ui): H["no_raw"](ui)
def no_write(path,raw,old): H["no_write"](path,{"bom":True},raw,old)


def actual_tab(ui,filename):
    return until(lambda:next((n["key"] for n in ui.tree() if n.get("role")=="tab" and n.get("label")==filename and (n.get("key") or "").startswith("select-")),None),
                 f"actual tab absent: {filename}")


def tap_tab(ui,filename):
    t=actual_tab(ui,filename);ui.tap(t);return t


def visible_state(ui):
    n=field(ui)
    return dict(text=n.get("text"),selection=n.get("selection"),focused=n.get("focused"),
                raw_hint=(node(ui,"live-source-hint") or {}).get("label"),
                pending=bool(node(ui,"live-pending")),
                conflict=bool(node(ui,"external-conflict")))


def lf(s):
    return (s or "").replace("\r\n","\n")


def expect_field_focused(ui):
    assert field(ui).get("focused"),"native input not focused"


@contextmanager
def host(binary,run,raw,shown,*,size=SCREEN,scale=1,theme="light",extra=(),allow_raw=False,watching=False,autosave=False,duration=180):
    run.mkdir(parents=True)
    path=run/"Actual.md";path.write_bytes(BOM+raw.encode());before=stamp(path)
    with H["Inspector"](binary,run/"host",[path,*extra],watching=watching,autosave=autosave,
                        size=size,scale=scale,theme=theme,duration=duration) as ui:
        ui.rpc("hello",timeout=45)
        if extra: tap_tab(ui,"Actual.md")
        mode(ui,"live",shown)
        if not allow_raw: no_raw(ui)
        idle(ui);no_write(path,raw,before)
        screenshot(ui,run/"initial-window.png")
        yield ui,path,before


def attempt(ui,path,run,raw,expected,expected_view,*,same_view=False):
    """Call after real action on a verified native precondition.

    In baseline mode return a measured transition classification. Setup,
    transport, focus, and projection failures throw normally and cannot count
    as a baseline reproduction. Correct bytes are surprising baseline green.
    """
    idle(ui)
    post=visible_state(ui)
    screenshot(ui,run/"after-operation-window.png")
    key(ui,"s",cmd=True)
    if not BASELINE:
        display(ui,expected_view);no_pending(ui)
        until(lambda:path.read_bytes()==BOM+expected.encode(),"structural Save did not produce exact expected bytes")
        exact(path,expected)
        return None
    # Save is usually synchronous, but give the real tool frame and a brief
    # bounded settle before measuring. Visible positive + stale disk is
    # classified separately rather than claiming missing planner behavior.
    idle(ui);time.sleep(.8);idle(ui)
    actual=path.read_bytes()
    detail=dict(post=post,actual_sha256=hashlib.sha256(actual).hexdigest(),
                actual_bytes_hex=actual.hex(),expected_bytes_hex=(BOM+expected.encode()).hex(),
                expected_visible=expected_view,stamp=stamp(path))
    if actual==BOM+expected.encode() and lf(post["text"])==lf(expected_view) and not post["pending"]:
        detail["baseline_observation"]="UNEXPECTED_GREEN"
    elif same_view and actual==BOM+raw.encode() and not post["pending"]:
        ui.tap("mode-editor")
        try:
            native_source=until(lambda:n if (n:=field(ui)) and (n.get("label")=="Markdown source" or "source-" in str(n.get("path"))) else None,
                                "baseline same-view transition lacks authoritative Source field",seconds=5)
            detail["authoritative_source"]=native_source.get("text")
        except AssertionError:
            detail["authoritative_source"]=None
        if lf(detail["authoritative_source"])==lf(raw):
            detail["baseline_observation"]="ORIGINAL_BYTES_NOOP_OR_REFUSAL"
        elif detail["authoritative_source"] is None or lf(detail["authoritative_source"])==lf(expected):
            detail["baseline_observation"]="VISIBLE_TRANSITION_BUT_SAVE_NOT_CONFIRMED"
        else:
            detail["baseline_observation"]="WRONG_SOURCE_OR_VISIBLE_TRANSITION"
    elif actual==BOM+raw.encode() and (lf(post["text"])!=lf(expected_view) or post["pending"]):
        detail["baseline_observation"]="ORIGINAL_BYTES_NOOP_OR_REFUSAL"
    elif actual==BOM+raw.encode():
        detail["baseline_observation"]="VISIBLE_TRANSITION_BUT_SAVE_NOT_CONFIRMED"
    else:
        detail["baseline_observation"]="WRONG_SOURCE_OR_VISIBLE_TRANSITION"
    return detail


def undo_redo(ui,path,raw,shown,expected,expected_view,before,after):
    # Canonical transaction sequence. Assert original directional native
    # selection after Undo, then intentional caret after Redo, before Save.
    key(ui,"z",cmd=True);display(ui,shown);selected(ui,before);save(ui,path,raw)
    key(ui,"z",cmd=True,shift=True);display(ui,expected_view);selected(ui,after);save(ui,path,expected)


def b01(binary,out,backspace=False):
    with host(binary,out,PARA,PARA) as (ui,p,st):
        at=offset(ui,"After文") if backspace else offset(ui,"Before中",len("Before中"))
        point=pointer(ui,at);selected(ui,[at,at]);expect_field_focused(ui)
        no_write(p,PARA,st)
        action="Backspace" if backspace else "Delete"
        screenshot(ui,out/"boundary-before.png")
        key(ui,action)
        obs=attempt(ui,p,out,PARA,PARA_JOIN,PARA_JOIN)
        if obs is not None:return dict(action=action,precondition_verified=True,caret_before=[at,at],point=point,**obs)
        caret=offset(ui,"Before中After文",len("Before中"));selected(ui,[caret,caret])
        undo_redo(ui,p,PARA,PARA,PARA_JOIN,PARA_JOIN,[at,at],[caret,caret])
        mode(ui,"editor",PARA_JOIN);exact(p,PARA_JOIN)
        return dict(action=action,point=point,caret_before=at,caret_after=caret,exact_source=True)


def b02(binary,out,backspace=False):
    with host(binary,out,ORDERED,ORDERED_VIEW) as (ui,p,st):
        # Grapheme 👩‍💻 has ZWJ; accepted W2a native movement verifies offsets,
        # never assumes scalar count or bytes equal glyph count.
        at=offset(ui,"重复文",0,0) if backspace else offset(ui,"前👩‍💻",len("前👩‍💻"))
        point=pointer(ui,at);selected(ui,[at,at]);expect_field_focused(ui)
        no_write(p,ORDERED,st)
        action="Backspace" if backspace else "Delete"
        screenshot(ui,out/"ordered-peer-before.png");key(ui,action)
        obs=attempt(ui,p,out,ORDERED,ORDERED_JOIN,ORDERED_JOIN_VIEW)
        if obs is not None:return dict(action=action,precondition_verified=True,caret_before=at,point=point,**obs)
        caret=offset(ui,"前👩‍💻重复文",len("前👩‍💻"));selected(ui,[caret,caret])
        # Verify surviving ordinal spellings 009 and 011, not renumbered.
        H["ordinal_nodes"](ui,out,[9,11],"after-join")
        undo_redo(ui,p,ORDERED,ORDERED_VIEW,ORDERED_JOIN,ORDERED_JOIN_VIEW,[at,at],[caret,caret])
        mode(ui,"editor",ORDERED_JOIN);exact(p,ORDERED_JOIN)
        return dict(action=action,point=point,caret_before=at,caret_after=caret,duplicate_sibling_unchanged=True)


def b03(binary,out,reverse=True):
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    with host(binary,out/"native",CUT,CUT_VIEW,extra=[sink]) as (ui,p,st):
        l=offset(ui,"AlphaBeta",len("Alpha"));r=offset(ui,"GammaDelta",len("Gamma"),0)
        pair=[r,l] if reverse else [l,r]
        directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        text=field(ui)["text"].encode()
        selected_text=text[l:r].decode()
        assert lf(selected_text)==lf(CUT_CLIPBOARD),("selected wrong visible clipboard payload",selected_text)
        no_write(p,CUT,st)
        screenshot(ui,out/"cross-peer-selection.png");key(ui,"x",cmd=True)
        obs=attempt(ui,p,out/"native",CUT,CUT_JOIN,CUT_JOIN_VIEW)
        if obs is not None:
            return dict(precondition_verified=True,selection=pair,selected_text=selected_text,**obs)
        caret=offset(ui,"AlphaDelta",len("Alpha"));selected(ui,[caret,caret])
        # Use actual OS/UI clipboard route: Ctrl+V into a different Source doc,
        # not inspector synthetic paste payload.
        tap_tab(ui,"Clipboard.md");mode(ui,"editor","target:\r\n")
        walk(ui,len("target:"));key(ui,"v",cmd=True)
        # Explicit exact candidates only; clipboard tunneling may normalize
        # the exchanged CRLF to LF, unlike canonical structural source edits.
        candidates=("target:Beta\r\nGamma\r\n","target:Beta\nGamma\r\n")
        sink_expected=until(lambda: n if (n:=field(ui).get("text")) in candidates else None,
                            "clipboard sink did not contain the exact selected visible text")
        display(ui,sink_expected);save(ui,sink,sink_expected)
        screenshot(ui,out/"real-clipboard-sink.png")
        tap_tab(ui,"Actual.md");mode(ui,"live",CUT_JOIN_VIEW)
        selected(ui,[caret,caret])
        undo_redo(ui,p,CUT,CUT_VIEW,CUT_JOIN,CUT_JOIN_VIEW,pair,[caret,caret])
        exact(sink,sink_expected)
        return dict(selection=pair,clipboard=CUT_CLIPBOARD,caret_after=caret,sink_exact=True)


def indent_geometry(ui,run,stage,*,nested,descendant,long=False):
    """Layout proof from real caret rectangles at actual editable body starts.

    No source-column approximation: task, ordered marker, and nested bullet
    affordances may consume different glyph widths. Their resulting body
    positions must agree for actual sibling rows.
    """
    targets={"parent":offset(ui,"Parent"),"alpha":offset(ui,"Alpha"),
             "descendant":offset(ui,descendant),
             "beta-selected":offset(ui,"Beta  ",0,0),
             "beta-outer":offset(ui,"Beta  ",0,1)}
    geometry={}
    for name,at in targets.items():
        actual=H["caret_at"](ui,at)
        selected(ui,[at,at])
        vx,vy,vw,vh=node(ui,"live-viewport")["rect"]
        x,y,w,h=actual
        assert vx<=x<vx+vw and vy<=y+h/2<vy+vh,("body caret not visibly laid out",stage,name,actual,[vx,vy,vw,vh])
        geometry[name]={"offset":at,"caret":actual,"field_rect":field(ui)["rect"]}
        screenshot(ui,run/f"{stage}-{name}-caret.png")
    xs={name:g["caret"][0] for name,g in geometry.items()}
    # Logical-point tolerance for subpixel glyph origins. A nested row needs
    # real visible separation, not merely a positive fractional rounding bias.
    tol=2.5
    shift=6.0
    assert abs(xs["beta-outer"]-xs["parent"])<=tol,("unselected outer sibling moved horizontally",stage,xs)
    if not nested:
        assert abs(xs["alpha"]-xs["parent"])<=tol and abs(xs["beta-selected"]-xs["parent"])<=tol,("same-list root task vs numbered body misaligned",stage,xs)
        assert xs["descendant"]>=xs["alpha"]+shift,("original nested child not to the right of its parent",stage,xs)
    else:
        assert xs["alpha"]>=xs["parent"]+shift,("indented alpha still left of its parent body",stage,xs)
        assert abs(xs["alpha"]-xs["beta-selected"])<=tol,("indented sibling tasks misaligned",stage,xs)
        assert xs["descendant"]>=xs["alpha"]+shift,("moved descendant not deeper than selected parent",stage,xs)
    wrap=None
    if long:
        start=geometry["descendant"]
        end_at=offset(ui,descendant,len(descendant));end=H["caret_at"](ui,end_at)
        selected(ui,[end_at,end_at])
        end_field=field(ui)["rect"]
        # Real scroll may move the entire input during caret reveal; measure
        # the relative line positions within that actual native input box.
        delta=(end[1]-end_field[1])-(start["caret"][1]-start["field_rect"][1])
        height=max(end[3],start["caret"][3])
        assert delta>=height*.9,("long descendant did not genuinely wrap",stage,start,end,end_field,delta)
        wrap={"start":start,"end":end,"end_field":end_field,"relative_vertical_distance":delta,"line_height":height}
        screenshot(ui,run/f"{stage}-descendant-wrapped-end.png")
    return {"body_x":xs,"carets":geometry,"nested":nested,"wrap":wrap}


def set_dark_indent(ui,run,shown):
    helper=runpy.run_path(str(HELPER_DIR/"verify-live-edit.py"))
    helper["set_product_dark"].__globals__.update({k:H[k] for k in ("Inspector","node","until","key","screenshot")})
    helper["set_product_dark"](ui)
    mode(ui,"live",shown)
    from PIL import Image
    screenshot(ui,run/"dark-narrow-indent.png")
    with Image.open(run/"dark-narrow-indent.png") as im:
        assert abs(im.width/620-1.5)<.06,("actual 150% scale not present",im.size)
        assert max(im.convert("RGB").getpixel((im.width-22,im.height-45)))<100,"actual dark app pixels absent"


def b05(binary,out,narrow=False):
    # Same certified syntax, with long *ordinary body* descendant in narrow
    # variant. No text normalization/rewrites; expected source is predetermined.
    descendant=("Descendant " + "中文长文本 repeated wrap text "*5 + "末尾") if narrow else "Descendant"
    original=INDENT.replace("Descendant",descendant,1)
    changed=INDENTED.replace("Descendant",descendant,1)
    shown=INDENT_VIEW.replace("Descendant",descendant,1)
    with host(binary,out,original,shown,size=(620,720) if narrow else SCREEN,
              scale=1.5 if narrow else 1,theme="dark" if narrow else "light",
              duration=600 if narrow else 300) as (ui,p,st):
        if narrow:
            set_dark_indent(ui,out,shown)
            no_write(p,original,st)
        l=offset(ui,"Alpha");r=offset(ui,"Beta  ",len("Beta  "),0)
        pair=[r,l];directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        no_write(p,original,st)
        screenshot(ui,out/"contiguous-subtrees-before.png")
        # Historical baseline red only probes structural source behavior.
        # Layout acceptance is deliberately not a prerequisite of red.
        layout={}
        if not BASELINE:
            layout["before"]=indent_geometry(ui,out,"before-indent",nested=False,descendant=descendant,long=narrow)
            no_write(p,original,st)
            directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        key(ui,"Tab")
        obs=attempt(ui,p,out,original,changed,shown,same_view=True)
        if obs is not None:return dict(precondition_verified=True,selection=pair,**obs)
        # The native directional selection is checked before measurement moves
        # the caret. Reselect it only to perform the subsequent inverse command.
        selected(ui,pair);screenshot(ui,out/"contiguous-subtrees-after-indent.png")
        moved_stamp=stamp(p)
        layout["indented"]=indent_geometry(ui,out,"after-indent",nested=True,descendant=descendant,long=narrow)
        no_write(p,changed,moved_stamp)
        directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        key(ui,"Tab",shift=True);display(ui,shown);selected(ui,pair);save(ui,p,original)
        screenshot(ui,out/"contiguous-subtrees-after-inverse.png")
        inverted_stamp=stamp(p)
        layout["inverse"]=indent_geometry(ui,out,"after-inverse",nested=False,descendant=descendant,long=narrow)
        no_write(p,original,inverted_stamp)
        # The exact inverse also restores actual x positions, not just hierarchy.
        for label,x in layout["before"]["body_x"].items():
            assert abs(x-layout["inverse"]["body_x"][label])<=2.5,("inverse did not restore real body position",label,layout)
        # No reselect here: canonical Undo/Redo must recover the original
        # direction from the edit transaction, regardless of measurement caret.
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,pair);save(ui,p,changed)
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,pair);save(ui,p,original)
        key(ui,"z",cmd=True,shift=True);display(ui,shown);selected(ui,pair);save(ui,p,changed)
        key(ui,"z",cmd=True,shift=True);display(ui,shown);selected(ui,pair);save(ui,p,original)
        mode(ui,"editor",original);exact(p,original)
        return dict(selection=pair,marker_width=5,descendant_included=True,
                    duplicate_sibling_untouched=True,inverse=True,dark_narrow=narrow,layout=layout)

def seed_clipboard(ui,sink,seed="KEEP"):
    tap_tab(ui,sink.name);mode(ui,"editor",seed)
    ui.tap("input");key(ui,"a",cmd=True);selected(ui,[0,len(seed.encode())])
    key(ui,"c",cmd=True)


def consume_seed(ui,sink,seed="KEEP"):
    tap_tab(ui,sink.name);mode(ui,"editor",seed)
    ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True)
    display(ui,seed+seed);save(ui,sink,seed+seed)
    key(ui,"z",cmd=True);display(ui,seed);save(ui,sink,seed)


def certified_cut(ui,p,sink,raw,shown,want,view,pair,payload):
    """One selected Cut; verify bytes, visible clipboard, directed Undo and Redo."""
    key(ui,"x",cmd=True);display(ui,view);no_pending(ui);after=[min(pair)]*2
    selected(ui,after);save(ui,p,want)
    tap_tab(ui,sink.name);mode(ui,"editor","KEEP")
    ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True)
    exact_sink=until(lambda:v if (v:=field(ui).get("text")) in ("KEEP"+payload,"KEEP"+lf(payload)) else None,
                     "Cut did not copy the exact visible selection")
    save(ui,sink,exact_sink);key(ui,"z",cmd=True);display(ui,"KEEP");save(ui,sink,"KEEP")
    tap_tab(ui,"Actual.md");mode(ui,"live",view);selected(ui,after)
    undo_redo(ui,p,raw,shown,want,view,pair,after)
    key(ui,"z",cmd=True);display(ui,shown);selected(ui,pair);save(ui,p,raw)
    return dict(selection=pair,clipboard=payload,source_exact=True,undo_redo=True)


def history_empty(ui,run,filename="Actual.md"):
    t=actual_tab(ui,filename);event(ui,type="tap",button="secondary",key=t)
    until(lambda:node(ui,"tab-local-history"),"local history context command absent")
    ui.tap("tab-local-history")
    until(lambda:node(ui,"history-sidebar"),"no history page")
    until(lambda:any(n.get("text")=="No matching versions" for n in ui.tree()),
          "refusal unexpectedly created history or did not settle")
    assert not any((n.get("key") or "").startswith("history-item-") for n in ui.tree())
    screenshot(ui,run/"empty-history.png")
    ui.tap("history-back");until(lambda:node(ui,"input") and not node(ui,"history-sidebar"),"history did not return to editor")


def b04(binary,out,reverse=True,raw_cross=True):
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"KEEP")
    fence=chr(96)*3
    original=f'Before [Label](./private.md "Title") tail\r\n\r\n {fence}md\r\nRAW content\r\n{fence}\r\n\r\nAfter\r\n'
    shown=f'Before Label tail\r\n\r\n {fence}md\r\nRAW content\r\n{fence}\r\n\r\nAfter\r\n'
    with host(binary,out/"native",original,shown,extra=[sink],allow_raw=True) as (ui,p,st):
        assert node(ui,"live-source-hint"),"indented fence must remain an explicit raw object"
        seed_clipboard(ui,sink)
        tap_tab(ui,"Actual.md");mode(ui,"live",shown)
        l=offset(ui,"Label",2)
        r=offset(ui,"RAW content",3) if raw_cross else offset(ui," tail",3)
        pair=[r,l] if reverse else [l,r]
        directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        if not raw_cross:
            # Partial visible link label through following prose: retain the
            # exact destination/title, fence bytes and remaining suffix.
            screenshot(ui,out/"certified-link-selection.png")
            want=original.replace('[Label](./private.md "Title") ta','[La](./private.md "Title")')
            return certified_cut(ui,p,sink,original,shown,want,shown.replace("Label ta","La"),pair,"bel ta")
        screenshot(ui,out/"forbidden-selection.png")
        key(ui,"x",cmd=True);display(ui,shown);selected(ui,pair)
        no_pending(ui);key(ui,"s",cmd=True);idle(ui);no_write(p,original,st)
        consume_seed(ui,sink)
        tap_tab(ui,"Actual.md");mode(ui,"live",shown);selected(ui,pair)
        no_write(p,original,st)
        history_empty(ui,out)
        display(ui,shown);no_write(p,original,st)
        return dict(selection=pair,raw_cross=raw_cross,clipboard_unchanged=True,no_history=True)


def b06(binary,out,kind):
    if kind=="zero-sibling":
        raw="- First\r\n- Second\r\n";shown="First\r\nSecond\r\n"
        action=("Tab",{});needle="First";inside=1
    elif kind=="outdent-root":
        raw="- First\r\n- Second\r\n";shown="First\r\nSecond\r\n"
        action=("Tab",{"shift":True});needle="Second";inside=1
    else:
        fence=chr(96)*3
        raw=f"- First\r\n\r\n {fence}md\r\nRaw code\r\n{fence}\r\n\r\nTail\r\n"
        shown=f"First\r\n\r\n {fence}md\r\nRaw code\r\n{fence}\r\n\r\nTail\r\n"
        action=("Tab",{});needle="First";inside=1
    with host(binary,out,raw,shown,allow_raw=(kind=="raw")) as (ui,p,st):
        if kind=="raw":assert node(ui,"live-source-hint"),"indented fence must remain raw"
        a=offset(ui,needle,inside)
        if kind=="raw":
            b=offset(ui,"Raw code",2);directed(ui,b,a);pair=[b,a]
        else:
            pointer(ui,a);pair=[a,a]
        selected(ui,pair);expect_field_focused(ui)
        screenshot(ui,out/"blocked-command-before.png")
        key(ui,action[0],**action[1]);display(ui,shown);selected(ui,pair)
        no_pending(ui);key(ui,"s",cmd=True);idle(ui);no_write(p,raw,st)
        history_empty(ui,out);display(ui,shown);no_write(p,raw,st)
        return dict(kind=kind,selection=pair,refused_no_write=True,no_history=True)


def b07(binary,out):
    out.mkdir();other=out/"Other.md";other.write_bytes(BOM+PARA.encode());other_stamp=stamp(other)
    with host(binary,out/"native",PARA,PARA,extra=[other]) as (ui,p,st):
        tb=tap_tab(ui,"Other.md");mode(ui,"live",PARA)
        b_at=offset(ui,"Before中",len("Before中"));pointer(ui,b_at);selected(ui,[b_at,b_at])
        tap_tab(ui,"Actual.md");mode(ui,"live",PARA)
        l=offset(ui,"Before中",2);r=offset(ui,"After文",2)
        pair=[r,l];directed(ui,*pair);selected(ui,pair)
        # Same-content tabs, different selections means a queued UI tab-switch
        # plus key must not target the prior tab. Private stale callback injection
        # is not a user interaction and is not claimed by this replay.
        ui.rpc("input",{"events":[dict(t=0,type="tap",key=tb),dict(t=.25,type="key",name="Delete")]},timeout=30)
        idle(ui)
        current=visible_state(ui);tab_state=node(ui,tb)
        # The existing tab header is explicitly focusable. A queued Delete
        # following a mouse tab activation cannot edit the prior document,
        # nor a new document whose input hasn't received keyboard focus.
        screenshot(ui,out/"actual-queued-tab-focus.png")
        no_write(p,PARA,st)
        assert lf(current["text"])==lf(PARA) and not current["focused"] and tab_state and tab_state.get("focused"),(current,tab_state)
        no_pending(ui);no_write(other,PARA,other_stamp)
        # Enter the actual product's Live mode control on the already
        # active B document; verify its retained model selection before
        # deliberately clicking that real native caret.
        mode(ui,"live",PARA);expect_field_focused(ui);selected(ui,[b_at,b_at])
        point=pointer(ui,b_at);selected(ui,[b_at,b_at]);expect_field_focused(ui)
        key(ui,"Delete");queued=dict(path="tab-header-no-edit",tab=tab_state,attempt=current,actual_B_click=point)
        display(ui,PARA_JOIN);no_pending(ui);save(ui,other,PARA_JOIN)
        assert stamp(other)!=other_stamp
        no_write(p,PARA,st)
        b_after=offset(ui,"Before中After文",len("Before中"));selected(ui,[b_after,b_after])
        tap_tab(ui,"Actual.md");mode(ui,"live",PARA);selected(ui,pair);key(ui,"s",cmd=True);idle(ui);no_write(p,PARA,st)
        tap_tab(ui,"Other.md");mode(ui,"live",PARA_JOIN);selected(ui,[b_after,b_after])
        key(ui,"z",cmd=True);display(ui,PARA);selected(ui,[b_at,b_at]);save(ui,other,PARA)
        no_write(p,PARA,st)
        key(ui,"z",cmd=True,shift=True);display(ui,PARA_JOIN);save(ui,other,PARA_JOIN)
        tap_tab(ui,"Actual.md");mode(ui,"live",PARA);selected(ui,pair);no_write(p,PARA,st)
        screenshot(ui,out/"tab-A-selection-survived.png")
        return dict(active_B_operation_only=True,A_selection=pair,B_caret=b_at,queued_batch=True,
                    queued_focus_observation=queued,late_callback_private_api_not_injected=True)


def atomic_replace(path,raw):
    import os
    old=stamp(path);temp=path.with_name("external.tmp")
    with temp.open("xb") as f:
        f.write(BOM+raw.encode());f.flush();os.fsync(f.fileno())
    os.replace(temp,path);new=stamp(path)
    assert old["inode"]!=new["inode"];exact(path,raw)
    return new


def b08(binary,out,external=False):
    with host(binary,out,CUT,CUT_VIEW,watching=external,autosave=external) as (ui,p,st):
        l=offset(ui,"AlphaBeta",len("Alpha"));r=offset(ui,"GammaDelta",len("Gamma"),0)
        pair=[r,l];directed(ui,*pair);selected(ui,pair)
        event(ui,type="ime",preedit="候",cursor=[3,3])
        projected=CUT_VIEW.replace("Beta\r\nGamma","候",1)
        display(ui,projected);no_write(p,CUT,st)
        screenshot(ui,out/"active-ime.png")
        if external:
            fresh="009) External replacement\r\n010) 最新磁盘内容\r\n"
            fresh_view="External replacement\r\n最新磁盘内容\r\n"
            fresh_stamp=atomic_replace(p,fresh)
            until(lambda:node(ui,"external-conflict"),"watcher did not surface actual conflict",seconds=15)
            display(ui,projected)
            key(ui,"Tab");idle(ui);exact(p,fresh);assert stamp(p)==fresh_stamp
            key(ui,"s",cmd=True);idle(ui);exact(p,fresh);assert stamp(p)==fresh_stamp
            event(ui,type="ime",preedit="")
            def settled():
                n=field(ui).get("text")
                if lf(n)==lf(fresh_view) and not node(ui,"external-conflict"):return "adopted-fresh"
                if lf(n)==lf(CUT_VIEW) and node(ui,"external-conflict"):return "explicit-conflict"
                return None
            state=until(settled,"IME cancellation neither preserved explicit conflict nor adopted fresh file")
            key(ui,"s",cmd=True);idle(ui);exact(p,fresh);assert stamp(p)==fresh_stamp
            screenshot(ui,out/"watcher-after-cancel.png")
            return dict(preedit_selection=pair,newer_disk_never_overwritten=True,transition=state)
        key(ui,"Tab");idle(ui);no_write(p,CUT,st)
        event(ui,type="ime",preedit="");display(ui,CUT_VIEW);selected(ui,pair)
        no_pending(ui);key(ui,"s",cmd=True);idle(ui);no_write(p,CUT,st)
        history_empty(ui,out);display(ui,CUT_VIEW);no_write(p,CUT,st)
        return dict(preedit_selection=pair,cancel_unchanged=True,no_history=True)


def drag_between(ui,a,b):
    # Both endpoints must be co-visible actual measured native carets.
    ga=H["caret_at"](ui,a);origin=field(ui)["rect"]
    gb=H["caret_at"](ui,b);assert abs(field(ui)["rect"][1]-origin[1])<1,("selection endpoints cannot be co-visible",ga,gb)
    ga2=H["caret_at"](ui,a);assert abs(ga2[0]-ga[0])<1 and abs(ga2[1]-ga[1])<1,("layout changed while measuring drag",ga,ga2)
    x,y,w,h=ga2;u,v,ww,hh=gb
    p=(x+w*.20,y+h*.5);q=(u+ww*.20,v+hh*.5)
    viewport=node(ui,"live-viewport")["rect"];vx,vy,vw,vh=viewport
    assert all(vx<=xx<vx+vw and vy<=yy<vy+vh for xx,yy in (p,q)),("drag points not visible",p,q,viewport)
    ui.rpc("input",{"events":[
        dict(t=0,type="move",x=p[0],y=p[1]),
        dict(t=.05,type="down",x=p[0],y=p[1]),
        dict(t=.15,type="move",x=(p[0]+q[0])/2,y=(p[1]+q[1])/2),
        dict(t=.35,type="move",x=q[0],y=q[1]),
        dict(t=.50,type="up",x=q[0],y=q[1])
    ]},timeout=30)
    selected(ui,[a,b]);return dict(points=[p,q],endpoint_carets=[ga2,gb])


def b09(binary,out,reverse=True):
    first="宽屏也会换行 narrow wrapped prose with several words repeated twice " * 2 + "AlphaBeta"
    second="GammaDelta 后续正文 remains untouched at the boundary"
    raw=first+"\r\n\r\n"+second+"\r\n\r\nOutside tail\r\n"
    expected=first[:-len("Beta")]+"Delta"+second[len("GammaDelta"):]+"\r\n\r\nOutside tail\r\n"
    with host(binary,out,raw,raw,size=(620,720),scale=1.5,theme="dark") as (ui,p,st):
        h=runpy.run_path(str(HELPER_DIR/"verify-live-edit.py"))
        h["set_product_dark"].__globals__.update({k:H[k] for k in ("Inspector","node","until","key","screenshot")})
        h["set_product_dark"](ui);mode(ui,"live",raw)
        from PIL import Image
        screenshot(ui,out/"dark-narrow.png")
        with Image.open(out/"dark-narrow.png") as im:
            assert abs(im.width/620-1.5)<.06 and max(im.convert("RGB").getpixel((im.width-22,im.height-45)))<100
        a0=H["caret_at"](ui,0);f0=field(ui)["rect"];screenshot(ui,out/"wrap-first-line-caret.png")
        l=offset(ui,"AlphaBeta",len("Alpha"));la=H["caret_at"](ui,l);fl=field(ui)["rect"]
        delta=(la[1]-fl[1])-(a0[1]-f0[1]);height=max(a0[3],la[3])
        # One actual wrapped line has exactly one measured line-height of
        # vertical displacement, not strictly greater than a line-height.
        assert delta>=height*.9,("long paragraph did not actually wrap",a0,la,f0,fl,delta,height)
        screenshot(ui,out/"wrap-endpoint-caret.png")
        r=offset(ui,"GammaDelta",len("Gamma"));pair=[r,l] if reverse else [l,r]
        witness=drag_between(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        no_write(p,raw,st);screenshot(ui,out/"actual-drag-selection.png")
        key(ui,"x",cmd=True);display(ui,expected);no_pending(ui);save(ui,p,expected)
        at=offset(ui,"AlphaDelta",len("Alpha"));selected(ui,[at,at])
        undo_redo(ui,p,raw,raw,expected,expected,pair,[at,at])
        mode(ui,"editor",expected);exact(p,expected)
        return dict(selection=pair,measured_wrap=True,relative_wrap_delta=delta,line_height=height,pointer=witness,caret_after=at)

def b03_copy(binary,out,reverse=True):
    """Positive cross-peer Copy with an independent real source tab sink."""
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    with host(binary,out/"native",CUT,CUT_VIEW,extra=[sink]) as (ui,p,st):
        l=offset(ui,"AlphaBeta",len("Alpha"));r=offset(ui,"GammaDelta",len("Gamma"),0)
        pair=[r,l] if reverse else [l,r]
        directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        selection=field(ui)["text"].encode()[l:r].decode()
        assert lf(selection)==lf(CUT_CLIPBOARD)
        key(ui,"c",cmd=True);display(ui,CUT_VIEW);selected(ui,pair);no_pending(ui)
        no_write(p,CUT,st)
        tap_tab(ui,"Clipboard.md");mode(ui,"editor","target:\r\n")
        walk(ui,len("target:"));key(ui,"v",cmd=True)
        candidates=("target:Beta\r\nGamma\r\n","target:Beta\nGamma\r\n")
        sink_expected=until(lambda:n if (n:=field(ui).get("text")) in candidates else None,
                            "actual copied clipboard did not equal visible selected text")
        save(ui,sink,sink_expected);screenshot(ui,out/"copy-sink.png")
        tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW);selected(ui,pair)
        no_write(p,CUT,st);history_empty(ui,out);no_write(p,CUT,st)
        exact(sink,sink_expected)
        return dict(selection=pair,clipboard=CUT_CLIPBOARD,sink_actual=sink_expected,
                    no_source_write=True,no_history=True)


def selected_delete(binary,out,action="Delete",reverse=True):
    """Selected Delete/Backspace is a canonical splice, not Cut or caret Delete."""
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"KEEP")
    with host(binary,out/"native",CUT,CUT_VIEW,extra=[sink]) as (ui,p,st):
        seed_clipboard(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW)
        l=offset(ui,"AlphaBeta",len("Alpha"));r=offset(ui,"GammaDelta",len("Gamma"),0)
        pair=[r,l] if reverse else [l,r]
        directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        assert lf(field(ui)["text"].encode()[l:r].decode())==lf(CUT_CLIPBOARD)
        no_write(p,CUT,st)
        screenshot(ui,out/"selected-deletion-before.png");key(ui,action)
        obs=attempt(ui,p,out/"native",CUT,CUT_JOIN,CUT_JOIN_VIEW)
        if obs is not None:return dict(precondition_verified=True,action=action,selection=pair,**obs)
        caret=offset(ui,"AlphaDelta",len("Alpha"));selected(ui,[caret,caret])
        consume_seed(ui,sink)
        tap_tab(ui,"Actual.md");mode(ui,"live",CUT_JOIN_VIEW);selected(ui,[caret,caret])
        undo_redo(ui,p,CUT,CUT_VIEW,CUT_JOIN,CUT_JOIN_VIEW,pair,[caret,caret])
        mode(ui,"editor",CUT_JOIN);exact(p,CUT_JOIN)
        return dict(action=action,selection=pair,caret_after=caret,clipboard_unchanged=True,
                    canonical_undo_redo=True)


def b06_noninterrupting_indent(binary,out):
    """Non-1 nested ordered list cannot interrupt a parent paragraph.
    Without an authored blank separator renumbering/inserting a blank would
    change Markdown meaning. Refuse rather than invent either.
    """
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"KEEP")
    original=INDENT.replace("009) Parent\r\n\r\n","009) Parent\r\n",1)
    shown=INDENT_VIEW.replace("Parent\r\n\r\n","Parent\r\n",1)
    with host(binary,out/"native",original,shown,extra=[sink]) as (ui,p,st):
        seed_clipboard(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",shown)
        l=offset(ui,"Alpha");r=offset(ui,"Beta  ",len("Beta  "),0)
        pair=[r,l];directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        screenshot(ui,out/"no-authored-blank-before.png")
        key(ui,"Tab");display(ui,shown);selected(ui,pair);no_pending(ui)
        key(ui,"s",cmd=True);idle(ui);no_write(p,original,st)
        consume_seed(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",shown);selected(ui,pair)
        no_write(p,original,st);history_empty(ui,out);no_write(p,original,st)
        mode(ui,"editor",original);exact(p,original)
        return dict(selection=pair,refused_no_blank_or_renumber=True,
                    clipboard_unchanged=True,no_history=True)


def incompatible_peers(binary,out,first_prefix,second_prefix):
    """Unequal task kinds block a collapsed join; an explicit cross-peer selection can be cut."""
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"KEEP")
    raw=first_prefix+"Left甲\r\n"+second_prefix+"Right乙\r\n- Sibling\r\n"
    shown="Left甲\r\nRight乙\r\nSibling\r\n"
    with host(binary,out/"native",raw,shown,extra=[sink]) as (ui,p,st):
        seed_clipboard(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",shown)
        actual_tasks=sum(1 for prefix in (first_prefix,second_prefix) if "[" in prefix)
        H["tasks"](ui,actual_tasks)
        actions=[]
        for action,at in (("Delete",offset(ui,"Left甲",len("Left甲"))),
                          ("Backspace",offset(ui,"Right乙"))):
            point=pointer(ui,at);selected(ui,[at,at]);expect_field_focused(ui)
            key(ui,action);display(ui,shown);selected(ui,[at,at]);no_pending(ui)
            key(ui,"s",cmd=True);idle(ui);no_write(p,raw,st)
            actions.append(dict(action=action,caret=at,point=point))
        # Blocked collapsed gestures created no history and preserved the
        # real clipboard. Explicit noncollapsed selections have a different contract.
        consume_seed(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",shown);history_empty(ui,out)
        no_write(p,raw,st)
        for reverse in (False,True):
            l=offset(ui,"Left甲",len("Left"));r=offset(ui,"Right乙",len("Right"))
            pair=[r,l] if reverse else [l,r]
            directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
            screenshot(ui,out/("reverse-cut.png" if reverse else "forward-cut.png"))
            actions.append(certified_cut(ui,p,sink,raw,shown,first_prefix+"Left乙\r\n- Sibling\r\n",
                                         "Left乙\r\nSibling\r\n",pair,"甲\r\nRight"))
        mode(ui,"editor",raw);exact(p,raw)
        return dict(prefixes=[first_prefix,second_prefix],actions=actions,original_restored=True)

def b08_blocked_key(binary,out,action,reverse=True):
    """Real native preedit protects a directional cross-peer selection.

    These are Rune inspector IME and key events on Linux; platform IME
    implementations can process input before Nomder receives a key. We assert
    the documented blocked event route, not behavior of an arbitrary OS IME.
    """
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"KEEP")
    with host(binary,out/"native",CUT,CUT_VIEW,extra=[sink]) as (ui,p,st):
        seed_clipboard(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW)
        l=offset(ui,"AlphaBeta",len("Alpha"));r=offset(ui,"GammaDelta",len("Gamma"),0)
        pair=[r,l] if reverse else [l,r]
        directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
        composed=CUT_VIEW.replace("Beta\r\nGamma","候",1)
        event(ui,type="ime",preedit="候",cursor=[3,3]);display(ui,composed);no_write(p,CUT,st)
        screenshot(ui,out/"active-preedit-before-key.png")
        if action=="Cut":
            key(ui,"x",cmd=True)
        else:
            key(ui,action)
        # Assert the actual blocked route: this native event must not apply a
        # structural operation, consume selected bodies, or commit the mirror.
        # The platform may instead deliver a new IME preedit; we don't generate
        # such a change here, and verify explicit cancellation below.
        display(ui,composed);no_pending(ui);idle(ui);no_write(p,CUT,st)
        screenshot(ui,out/"active-preedit-after-key.png")
        event(ui,type="ime",preedit="");display(ui,CUT_VIEW);selected(ui,pair)
        no_pending(ui);key(ui,"s",cmd=True);idle(ui);no_write(p,CUT,st)
        consume_seed(ui,sink)
        tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW);selected(ui,pair)
        no_write(p,CUT,st);history_empty(ui,out);no_write(p,CUT,st)
        mode(ui,"editor",CUT);exact(p,CUT)
        return dict(action=action,selection=pair,blocked_event_display_preserved=True,
                    explicit_cancel_restored_direction=True,clipboard_unchanged=True,
                    no_source_write=True,no_history=True,platform_ime_not_claimed=True)


def b04_cross_peer_paste(binary,out,reverse=True):
    """No structural Paste implementation yet: actual prior clipboard preserved.

    Independently witness exact attempted visible version through the explicit
    Copy Attempted Version action, which intentionally changes clipboard. A
    normal refusal + discard must not change the clipboard by itself.
    """
    out.mkdir();sink=out/"Clipboard.md";sink.write_bytes(BOM+b"KEEP")
    with host(binary,out/"native",CUT,CUT_VIEW,extra=[sink]) as (ui,p,st):
        seed_clipboard(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW)
        l=offset(ui,"AlphaBeta",len("Alpha"));r=offset(ui,"GammaDelta",len("Gamma"),0)
        pair=[r,l] if reverse else [l,r]
        proposed=CUT_VIEW.replace("Beta\r\nGamma","KEEP",1)
        pending_observations=[]
        def refuse_paste(stage):
            directed(ui,*pair);selected(ui,pair);expect_field_focused(ui)
            screenshot(ui,out/f"{stage}-before-paste.png")
            # Native clipboard shortcut, not fake paste with provided payload.
            key(ui,"v",cmd=True)
            banner=until(lambda:node(ui,"live-pending"),"unsupported cross-peer paste did not retain attempted version")
            assert banner.get("opacity",1)>.5 and banner["rect"][2]>0 and banner["rect"][3]>0,banner
            display(ui,CUT_VIEW)
            # While the explicit pending recovery gate denies native editor
            # access, Rune's inspector may deliberately omit the selection.
            # Record this, never count None as a preserved direction. The
            # exact anchor/focus is independently mandatory after Discard.
            pending_field=field(ui)
            pending_selection=pending_field.get("selection")
            assert pending_selection==pair or (pending_selection is None and not pending_field.get("focused")),(pair,pending_field)
            pending_observations.append(dict(stage=stage,selection=pending_selection,focused=pending_field.get("focused"),label=pending_field.get("label")))
            no_write(p,CUT,st)
            key(ui,"s",cmd=True);idle(ui)
            assert node(ui,"live-pending"),"Save silently discarded unresolved attempted version"
            no_write(p,CUT,st)
            screenshot(ui,out/f"{stage}-pending.png")
        def discard():
            until(lambda:node(ui,"live-discard"),"missing explicit discard action")
            ui.tap("live-discard");until(lambda:not node(ui,"live-pending"),"discard did not clear pending")
            display(ui,CUT_VIEW);selected(ui,pair);no_write(p,CUT,st)
        # First attempt: no clipboard action inside pending banner.
        refuse_paste("first");discard()
        consume_seed(ui,sink)
        tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW);selected(ui,pair);no_write(p,CUT,st)

        # Independent second refusal with same prior seed; now deliberately
        # invoke recovery Copy before discarding to prove actual attempted bytes.
        seed_clipboard(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW)
        refuse_paste("recovery")
        until(lambda:node(ui,"live-copy-pending"),"missing Copy attempted version recovery action")
        ui.tap("live-copy-pending");assert node(ui,"live-pending")
        discard()
        tap_tab(ui,"Clipboard.md");mode(ui,"editor","KEEP")
        ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True)
        # Native clipboard bridge may normalize inserted CRLF to LF, but
        # every visible attempted byte other than that tunnel EOL is fixed.
        expected=("KEEP"+proposed,"KEEP"+lf(proposed))
        actual=until(lambda:n if (n:=field(ui).get("text")) in expected else None,
                     "Copy Attempted Version did not recover exact visible proposed text")
        display(ui,actual);save(ui,sink,actual);screenshot(ui,out/"actual-recovered-attempt.png")
        tap_tab(ui,"Actual.md");mode(ui,"live",CUT_VIEW);selected(ui,pair)
        no_write(p,CUT,st);history_empty(ui,out);no_write(p,CUT,st)
        mode(ui,"editor",CUT);exact(p,CUT)
        return dict(selection=pair,clipboard_preserved_without_explicit_copy=True,
                    attempted_visible_version=proposed,exact_recovery_sink=actual,
                    pending_observations=pending_observations,
                    directed_selection_verified_after_discard=True,
                    source_unchanged=True,no_history=True)


def ordinary_plain_delete(binary,out):
    """W1 regression: a plain full-document selection is not structural markup."""
    raw="Plain 中文\r\n\r\nSecond paragraph\r\n"
    with host(binary,out,raw,raw) as (ui,p,st):
        click=offset(ui,"Plain",1);pointer(ui,click);selected(ui,[click,click])
        expect_field_focused(ui)
        key(ui,"F6",shift=True);selected(ui,[click,click]);expect_field_focused(ui)
        no_write(p,raw,st)
        ui.tap("input");key(ui,"a",cmd=True)
        pair=[0,len(field(ui)["text"].encode())];selected(ui,pair)
        screenshot(ui,out/"plain-selected-before.png")
        key(ui,"Delete");display(ui,"");no_pending(ui);selected(ui,[0,0]);save(ui,p,"")
        key(ui,"z",cmd=True);display(ui,raw);selected(ui,pair);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);display(ui,"");selected(ui,[0,0]);save(ui,p,"")
        key(ui,"z",cmd=True);display(ui,raw);selected(ui,pair);save(ui,p,raw)
        mode(ui,"editor",raw);exact(p,raw)
        return dict(original_selection=pair,plain_delete=True,canonical_undo_redo=True,bom_crlf_preserved=True)

POSITIVES={
    "B01-delete":lambda b,o:b01(b,o,False),
    "B01-backspace":lambda b,o:b01(b,o,True),
    "B02-delete":lambda b,o:b02(b,o,False),
    "B02-backspace":lambda b,o:b02(b,o,True),
    "B03-forward":lambda b,o:b03(b,o,False),
    "B03-reverse":lambda b,o:b03(b,o,True),
    "B05":b05,
    "B03-selected-delete-forward":lambda b,o:selected_delete(b,o,"Delete",False),
    "B03-selected-delete-reverse":lambda b,o:selected_delete(b,o,"Delete",True),
    "B03-selected-backspace-forward":lambda b,o:selected_delete(b,o,"Backspace",False),
    "B03-selected-backspace-reverse":lambda b,o:selected_delete(b,o,"Backspace",True),
}
CASES=dict(POSITIVES,**{
    "B05-dark-narrow":lambda b,o:b05(b,o,True),
    "B08-preedit-backspace":lambda b,o:b08_blocked_key(b,o,"Backspace"),
    "B08-preedit-delete":lambda b,o:b08_blocked_key(b,o,"Delete"),
    "B08-preedit-tab":lambda b,o:b08_blocked_key(b,o,"Tab"),
    "B08-preedit-cut":lambda b,o:b08_blocked_key(b,o,"Cut"),
    "B08-preedit-cut-forward":lambda b,o:b08_blocked_key(b,o,"Cut",False),
    "B04-peer-paste-forward":lambda b,o:b04_cross_peer_paste(b,o,False),
    "B04-peer-paste-reverse":lambda b,o:b04_cross_peer_paste(b,o,True),
    "W1-plain-full-selection-delete":ordinary_plain_delete,
    "B03-copy-forward":lambda b,o:b03_copy(b,o,False),
    "B03-copy-reverse":lambda b,o:b03_copy(b,o,True),
    "B06-ordered-no-blank":b06_noninterrupting_indent,
    "B06-checked-unchecked":lambda b,o:incompatible_peers(b,o,"- [X] ","- [ ] "),
    "B06-unchecked-checked":lambda b,o:incompatible_peers(b,o,"- [ ] ","- [x] "),
    "B06-plain-task":lambda b,o:incompatible_peers(b,o,"- ","- [ ] "),
    "B06-task-plain":lambda b,o:incompatible_peers(b,o,"- [x] ","- "),
    "B04-link-forward":lambda b,o:b04(b,o,False,False),
    "B04-link-reverse":lambda b,o:b04(b,o,True,False),
    "B04-raw-forward":lambda b,o:b04(b,o,False,True),
    "B04-raw-reverse":lambda b,o:b04(b,o,True,True),
    "B06-zero-sibling":lambda b,o:b06(b,o,"zero-sibling"),
    "B06-root-outdent":lambda b,o:b06(b,o,"outdent-root"),
    "B06-raw":lambda b,o:b06(b,o,"raw"),
    "B07":b07,
    "B08-ime-cancel":lambda b,o:b08(b,o,False),
    "B08-external":lambda b,o:b08(b,o,True),
    "B09-forward":lambda b,o:b09(b,o,False),
    "B09-reverse":lambda b,o:b09(b,o,True),
})


def main():
    global BASELINE,HELPER_DIR
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path);parser.add_argument("new_output",type=Path)
    parser.add_argument("--helper-dir",type=Path,default=Path(__file__).parent)
    parser.add_argument("--case",action="append",choices=CASES)
    parser.add_argument("--baseline",action="store_true")
    args=parser.parse_args();BASELINE=args.baseline;HELPER_DIR=args.helper_dir.resolve();bind(HELPER_DIR)
    binary=args.binary.resolve(strict=True);out=args.new_output.resolve();out.mkdir(parents=True,exist_ok=False)
    names=args.case or list(POSITIVES if BASELINE else CASES)
    if BASELINE:assert set(names)<=set(POSITIVES),"baseline only measures positive structural contracts"
    value=dict(binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),baseline=BASELINE,cases={},failures={},complete_acceptance=False)
    for name in names:
        try:
            value["cases"][name]=CASES[name](binary,out/name)
            print(name,value["cases"][name].get("baseline_observation","PASS"),flush=True)
        except Exception as e:
            import traceback
            value["failures"][name]=dict(error=repr(e),traceback=traceback.format_exc())
            print("FAIL",name,repr(e),flush=True)
        (out/"partial.json").write_text(json.dumps(value,ensure_ascii=False,indent=2)+"\n")
    value["complete_acceptance"]=not BASELINE and set(value["cases"])==set(CASES) and not value["failures"]
    if BASELINE:
        value["verified_red"]=[n for n,c in value["cases"].items() if c["baseline_observation"] in ("ORIGINAL_BYTES_NOOP_OR_REFUSAL","WRONG_SOURCE_OR_VISIBLE_TRANSITION")]
        value["unexpected_green"]=[n for n,c in value["cases"].items() if c["baseline_observation"]=="UNEXPECTED_GREEN"]
        value["inconclusive"]=[n for n,c in value["cases"].items() if c["baseline_observation"]=="VISIBLE_TRANSITION_BUT_SAVE_NOT_CONFIRMED"]
    (out/"result.json").write_text(json.dumps(value,ensure_ascii=False,indent=2)+"\n")
    print(json.dumps(dict(observed=len(value["cases"]),failures=len(value["failures"]),complete_acceptance=value["complete_acceptance"])))
    if BASELINE:
        # Unexpected success remains useful evidence, but isn't red; no count
        # from setup/transport/Save uncertainty is admitted as a verified red.
        raise SystemExit(1 if value["failures"] or value["inconclusive"] or value["unexpected_green"] else 0)
    raise SystemExit(1 if value["failures"] else 0)


if __name__=="__main__":main()
