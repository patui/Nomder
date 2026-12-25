#!/usr/bin/env python3
"""Native W3a fenced code replay, synthetic files only.

Use the independently built Linux tooling Release ELF, a fresh output directory
and the exact checkout tests as helpers. --baseline probes old W2b raw fence
presentation through actual input and Save; setup/transport errors do not count
as a red. Candidate must use the real native code body, not a raw source fallback.
No claim about physical GPU or OS-specific IME.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import runpy
import struct
import time

from PIL import Image

BOM=b"\xef\xbb\xbf"
EOL="\r\n"
BT=chr(96)
TL="~"
OPEN=BT*4+"rust"
CLOSE=BT*5
SCREEN=(1120,860)
H={}
BD={}
BASELINE=False
HELPER_DIR=None


def bind(directory):
    global H,BD
    H=runpy.run_path(str(directory/"verify-live-structures.py"));H["bind"](directory)
    H.update({k:H["bind"].__globals__[k] for k in ("Inspector","node","until","key","screenshot")})
    BD=runpy.run_path(str(directory/"verify-live-boundaries.py"));BD["bind"](directory)


def field(ui):return H["field"](ui)
def display(ui,s):return H["display"](ui,s)
def selected(ui,s):return H["selected"](ui,s)
def mode(ui,name,s=None):return H["mode"](ui,name,s)
def event(ui,**kw):return H["event"](ui,**kw)
def idle(ui):return H["idle"](ui)
def stamp(path):return H["stamp"](path)
def node(ui,k):return H["node"](ui,k)
def key(ui,k,**mods):return H["key"](ui,k,**mods)
def until(fn,msg,seconds=12):return H["until"](fn,msg,seconds=seconds)
def screenshot(ui,p):return H["screenshot"](ui,p)
def offset(ui,needle,inside=0,occurrence=0):return H["visible_offset"](ui,needle,inside=inside,occurrence=occurrence)
def pointer(ui,target):return H["click_boundary"](ui,target)
def walk(ui,target):return H["walk"](ui,target)
def directed(ui,a,b):return H["directional"](ui,a,b,pointer=True)
def caret_at(ui,t):return H["caret_at"](ui,t)
def tap_tab(ui,filename):return BD["tap_tab"](ui,filename)
def exact(p,raw):return H["exact"](p,{"bom":True},raw)
def save(ui,p,raw):return H["save"](ui,p,{"bom":True,"id":"W3a"},raw)
def no_write(p,raw,st):return H["no_write"](p,{"bom":True},raw,st)
def pending(ui):return bool(node(ui,"live-pending"))
def no_pending(ui):return H["no_pending"](ui)
def no_raw(ui):return H["no_raw"](ui)
def history_empty(ui,run,tag="empty-history"):
    if tag=="empty-history":return BD["history_empty"](ui,run)
    # Real same history check with distinct capture names, since Inspector
    # intentionally refuses to overwrite a prior screenshot.
    t=BD["actual_tab"](ui,"Actual.md");event(ui,type="tap",button="secondary",key=t)
    actual_node(ui,"tab-local-history");ui.tap("tab-local-history")
    actual_node(ui,"history-sidebar")
    until(lambda:any(n.get("text")=="No matching versions" for n in ui.tree()),"refused edit unexpectedly created history")
    assert not any((n.get("key") or "").startswith("history-item-") for n in ui.tree())
    screenshot(ui,run/(tag+".png"))
    ui.tap("history-back");until(lambda:node(ui,"input") and not node(ui,"history-sidebar"),"history did not return to editor")
def seed(ui,sink):return BD["seed_clipboard"](ui,sink)
def consume_seed(ui,sink):return BD["consume_seed"](ui,sink)
def lf(s):return (s or "").replace("\r\n","\n")


def fenced(body,*,opener=OPEN,closer=CLOSE,before="Before"+EOL*2,after=EOL+"After"+EOL):
    """Fixed synthetic fixture; body includes its terminal physical EOL.

    Hide opener's EOL and terminal body EOL+closer; preserve closing-line EOL.
    For all-CRLF fixture this yields the original body string before 'after'.
    Never derive expected text from a product parser or arbitrary user file.
    """
    assert body.endswith(EOL)
    return before+opener+EOL+body+closer+EOL+after, before+body+after


@contextmanager
def host(binary,run,raw,shown,*,extra=(),baseline_shown=None,allow_raw=False,size=SCREEN,scale=1,theme="light",watching=False,autosave=False,duration=180):
    run.mkdir(parents=True);path=run/"Actual.md";path.write_bytes(BOM+raw.encode());st=stamp(path)
    with H["Inspector"](binary,run/"host",[path,*extra],watching=watching,autosave=autosave,
                        size=size,scale=scale,theme=theme,duration=duration) as ui:
        ui.rpc("hello",timeout=45)
        if extra:tap_tab(ui,"Actual.md")
        mode(ui,"live",baseline_shown if BASELINE and baseline_shown is not None else shown)
        if not BASELINE and not allow_raw:no_raw(ui)
        idle(ui);no_write(path,raw,st);screenshot(ui,run/"initial-window.png")
        yield ui,path,st


def native_undo(ui,p,raw,shown,next_raw,next_shown,before,after,*,cross_mode=False):
    # Exact native visible directional selection after one canonical transaction.
    if cross_mode:
        mode(ui,"editor",next_raw);mode(ui,"live",next_shown)
    key(ui,"z",cmd=True);display(ui,shown);selected(ui,before);save(ui,p,raw)
    if cross_mode:
        mode(ui,"editor",raw);mode(ui,"live",shown)
    key(ui,"z",cmd=True,shift=True);display(ui,next_shown);selected(ui,after);save(ui,p,next_raw)


def actual_node(ui,name):
    n=until(lambda:node(ui,name),f"actual native element missing: {name}")
    x,y,w,h=n["rect"];assert n.get("opacity",1)>.5 and w>0 and h>0,n
    return n


def language_badge(ui,run,row,lang,stage):
    n=actual_node(ui,f"live-code-language-{row}")
    label=n.get("text") or n.get("label") or n.get("accessibleName") or ""
    assert lang.casefold() in label.casefold(),("language badge did not identify certified info",n,lang)
    assert not n.get("focusable"),("language badge unexpectedly editable/focusable",n)
    im,p=H["image_rect"](ui,run,stage+"-code-language",n["rect"])
    _,ink=H["contrast_points"](im)
    assert len(ink)>=4,("language badge has no actual painted glyphs",n,p)
    return dict(key=n["key"],label=label,rect=n["rect"],crop=p.name)


def baseline_projection(ui,p,raw,shown,body_needle,run,baseline_shown=None):
    """Actual old raw editor proof, not absence of a process or missing fixture."""
    expected=baseline_shown or raw
    display(ui,expected);assert lf(expected)!=lf(shown)
    hint=actual_node(ui,"live-source-hint")
    target=offset(ui,body_needle,1);point=pointer(ui,target);selected(ui,[target,target])
    # Native edit route even in raw fallback. Show the fixture truly works as
    # an input document, but has visible fence syntax, not W3a projection.
    event(ui,type="type",text="Q")
    new_raw=raw.replace(body_needle,body_needle[0]+"Q"+body_needle[1:],1)
    new_visible=expected.replace(body_needle,body_needle[0]+"Q"+body_needle[1:],1)
    display(ui,new_visible);save(ui,p,new_raw)
    screenshot(ui,run/"baseline-raw-fence-after-native-edit.png")
    key(ui,"z",cmd=True);display(ui,expected);save(ui,p,raw)
    mode(ui,"editor",raw);exact(p,raw)
    return dict(baseline_observation="RAW_FENCE_VISIBLE",verified_fixture=True,
                raw_hint=hint.get("label"),native_pointer=point,exact_raw_edit_and_undo=True)


def projection(binary,run,tilde=False):
    starter=TL*4+"python" if tilde else OPEN
    ending=TL*5 if tilde else CLOSE
    language="python" if tilde else "rust"
    body="let 中文=1;  "+EOL+"- [x] literal task"+EOL+"**not bold** | pipe"+EOL+EOL
    raw,shown=fenced(body,opener=starter,closer=ending)
    with host(binary,run,raw,shown,baseline_shown=raw) as (ui,p,st):
        if BASELINE:return baseline_projection(ui,p,raw,shown,"let 中文",run)
        badge=language_badge(ui,run,2,language,"initial")
        assert not H["semantic_nodes"](ui,"live-task-"),"literal task inside code produced an actual checkbox"
        # Fenced language and markers not in editable body; inline Markdown
        # spellings and trailing spaces are deliberately literal.
        assert starter not in field(ui)["text"] and ending not in field(ui)["text"]
        at=offset(ui,"let 中文",1);point=pointer(ui,at);selected(ui,[at,at])
        event(ui,type="type",text="Q")
        target=raw.replace("let 中文","lQet 中文",1)
        projected=shown.replace("let 中文","lQet 中文",1)
        display(ui,projected);no_pending(ui);selected(ui,[at+1,at+1]);no_write(p,raw,st)
        save(ui,p,target)
        screenshot(ui,run/"after-code-typing.png")
        native_undo(ui,p,raw,shown,target,projected,[at,at],[at+1,at+1],cross_mode=True)
        mode(ui,"editor",target);exact(p,target)
        return dict(language=language,badge=badge,native_pointer=point,exact_fence_spelling=True,literal_code_syntax=True)


def typing_commands(binary,run):
    raw,shown=fenced("- item"+EOL+"    nested literal"+EOL+"Last"+EOL)
    enter_raw=raw.replace("- item"+EOL,"- item"+EOL+EOL,1)
    enter_view=shown.replace("- item"+EOL,"- item"+EOL+EOL,1)
    tab_raw=enter_raw.replace("- item"+EOL+EOL,"- item"+EOL+"    "+EOL,1)
    tab_view=enter_view.replace("- item"+EOL+EOL,"- item"+EOL+"    "+EOL,1)
    with host(binary,run,raw,shown) as (ui,p,st):
        orig=offset(ui,"- item",len("- item"));pointer(ui,orig)
        key(ui,"Enter");display(ui,enter_view);no_pending(ui)
        at=offset(ui,"- item",len("- item"))+len(EOL)
        selected(ui,[at,at]);no_write(p,raw,st);save(ui,p,enter_raw)
        # Native Tab on new empty code row at column 0 follows default
        # CodeEditor four-space indentation, not Markdown subtree movement.
        key(ui,"Tab");display(ui,tab_view);no_pending(ui)
        selected(ui,[at+4,at+4]);save(ui,p,tab_raw)
        screenshot(ui,run/"literal-list-enter-code-tab.png")
        key(ui,"F6");until(lambda:(node(ui,"format-visibility")or{}).get("focused"),"F6 did not focus toolbar in code context")
        key(ui,"F6",shift=True);until(lambda:field(ui).get("focused"),"Shift+F6 did not return to native code")
        selected(ui,[at+4,at+4]);exact(p,tab_raw)
        key(ui,"z",cmd=True);display(ui,enter_view);selected(ui,[at,at]);save(ui,p,enter_raw)
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,[orig,orig]);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);display(ui,enter_view);save(ui,p,enter_raw)
        key(ui,"z",cmd=True,shift=True);display(ui,tab_view);save(ui,p,tab_raw)
        mode(ui,"editor",tab_raw);exact(p,tab_raw)
        return dict(native_enter=True,local_crlf=True,tab_spaces=4,no_markdown_list_continuation=True)


def clipboard_sink(ui,sink,selected_text,seed_text="target:"):
    tap_tab(ui,sink.name);mode(ui,"editor",seed_text+EOL)
    walk(ui,len(seed_text));key(ui,"v",cmd=True)
    candidates=(seed_text+selected_text+EOL,seed_text+lf(selected_text)+EOL)
    actual=until(lambda:n if (n:=field(ui).get("text")) in candidates else None,
                 "native clipboard did not contain exact selected visible code text")
    save(ui,sink,actual)
    return actual


def clipboard_code(binary,run,reverse=True):
    run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    raw,shown=fenced("AlphaBeta"+EOL+"GammaDelta"+EOL+"Tail"+EOL)
    cut_raw,cut_view=fenced("AlphaDelta"+EOL+"Tail"+EOL)
    paste_raw,paste_view=fenced("Alpha插入Delta"+EOL+"Tail"+EOL)
    payload="Beta"+EOL+"Gamma"
    with host(binary,run/"native",raw,shown,extra=[sink]) as (ui,p,st):
        l=offset(ui,"AlphaBeta",len("Alpha"));r=offset(ui,"GammaDelta",len("Gamma"))
        pair=[r,l] if reverse else [l,r]
        directed(ui,*pair);selected(ui,pair)
        assert lf(field(ui)["text"].encode()[l:r].decode())==lf(payload)
        key(ui,"c",cmd=True);display(ui,shown);selected(ui,pair);no_write(p,raw,st)
        copy_sink=clipboard_sink(ui,sink,payload)
        screenshot(ui,run/"actual-code-copy-source-sink.png")
        # Reset clipboard sink via real undo; ensure no source history from Copy.
        key(ui,"z",cmd=True);display(ui,"target:"+EOL);save(ui,sink,"target:"+EOL)
        tap_tab(ui,"Actual.md");mode(ui,"live",shown);selected(ui,pair);no_write(p,raw,st)
        history_empty(ui,run);display(ui,shown);no_write(p,raw,st)
        directed(ui,*pair);key(ui,"x",cmd=True)
        display(ui,cut_view);no_pending(ui);at=offset(ui,"AlphaDelta",len("Alpha"));selected(ui,[at,at])
        no_write(p,raw,st);save(ui,p,cut_raw)
        cut_sink=clipboard_sink(ui,sink,payload);assert cut_sink==copy_sink
        screenshot(ui,run/"actual-code-cut-source-sink.png")
        tap_tab(ui,"Actual.md");mode(ui,"live",cut_view);selected(ui,[at,at])
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,pair);save(ui,p,raw)
        # Seed actual clipboard with Chinese text through the second real
        # source tab. Copy it from Source, not a forced mirror paste payload.
        tap_tab(ui,"Clipboard.md");mode(ui,"editor",cut_sink)
        ui.tap("input");key(ui,"a",cmd=True);event(ui,type="type",text="插入")
        display(ui,"插入");key(ui,"a",cmd=True);key(ui,"c",cmd=True)
        tap_tab(ui,"Actual.md");mode(ui,"live",shown);selected(ui,pair)
        key(ui,"v",cmd=True);display(ui,paste_view);no_pending(ui)
        caret=offset(ui,"Alpha插入Delta",len("Alpha插入"));selected(ui,[caret,caret]);save(ui,p,paste_raw)
        screenshot(ui,run/"after-code-paste.png")
        native_undo(ui,p,raw,shown,paste_raw,paste_view,pair,[caret,caret])
        mode(ui,"editor",paste_raw);exact(p,paste_raw)
        return dict(selection=pair,copy_sink=copy_sink,cut_sink=cut_sink,paste_payload="插入",source_exact=True)


def ime_code(binary,run):
    raw,shown=fenced("  中文👩‍💻 e\u0301"+EOL+"Tail"+EOL)
    expected=raw.replace("中文","中好文",1);projection_expected=shown.replace("中文","中好文",1)
    with host(binary,run,raw,shown,autosave=True) as (ui,p,st):
        at=offset(ui,"中文",1);point=pointer(ui,at);selected(ui,[at,at])
        event(ui,type="ime",preedit="好",cursor=[3,3]);display(ui,projection_expected)
        time.sleep(2);no_write(p,raw,st);screenshot(ui,run/"code-preedit.png")
        event(ui,type="ime",preedit="");display(ui,shown);selected(ui,[at,at]);time.sleep(1);no_write(p,raw,st)
        history_empty(ui,run);display(ui,shown);no_write(p,raw,st)
        pointer(ui,at);event(ui,type="ime",preedit="好",cursor=[3,3]);event(ui,type="ime",commit="好")
        display(ui,projection_expected);selected(ui,[at+3,at+3]);save(ui,p,expected)
        native_undo(ui,p,raw,shown,expected,projection_expected,[at,at],[at+3,at+3],cross_mode=True)
        return dict(native_pointer=point,preedit_cancel_no_write=True,ime_code_commit_exact=True,emoji_combining_untouched=True)


def mixed_eol(binary,run):
    opener=BT*3+"txt"
    # Body terminal CRLF is protected, while the closing-line LF is exposed
    # after the last body caret. Internal LF remains an authored code newline.
    raw="Before\r\n\r\n"+opener+"\r\nfirst\n最后\r\n"+BT*4+"\n\nAfter\r\n"
    shown="Before\r\n\r\nfirst\n最后\n\nAfter\r\n"
    wanted=raw.replace("最后","最X后",1);view=shown.replace("最后","最X后",1)
    with host(binary,run,raw,shown) as (ui,p,st):
        assert field(ui)["text"]==shown,("wrong closing-EOL view projection",repr(field(ui)["text"]),repr(shown))
        at=offset(ui,"最后",1);pointer(ui,at);event(ui,type="type",text="X")
        display(ui,view);assert field(ui)["text"]==view;selected(ui,[at+1,at+1]);no_write(p,raw,st);save(ui,p,wanted)
        native_undo(ui,p,raw,shown,wanted,view,[at,at],[at+1,at+1])
        mode(ui,"editor",wanted);exact(p,wanted)
        return dict(local_lf_and_protected_crlf_preserved=True)


def pending_readonly(ui,shown):
    n=display(ui,shown)
    assert not n.get("focused") and n.get("selection") is None,("pending should expose no editable native selection",n)
    return dict(focused=n.get("focused"),selection=n.get("selection"))

def copy_attempt(ui,p,run,raw,shown,proposed,pair,sink,seed_text,original_stamp):
    # Explicit recovery copy proves actual pending visible bytes; this action
    # intentionally replaces clipboard after a separate no-copy refusal check.
    until(lambda:node(ui,"live-pending"),"guard did not retain attempted input")
    observation=pending_readonly(ui,shown);no_write(p,raw,original_stamp)
    key(ui,"s",cmd=True);idle(ui);no_write(p,raw,original_stamp)
    screenshot(ui,run/"pending-attempt.png")
    ui.tap("live-copy-pending");assert pending(ui)
    ui.tap("live-discard");until(lambda:not pending(ui),"discard did not clear pending attempt")
    display(ui,shown);selected(ui,pair);no_write(p,raw,original_stamp)
    tap_tab(ui,sink.name);mode(ui,"editor",seed_text)
    ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True)
    values=(seed_text+proposed,seed_text+lf(proposed))
    recovered=until(lambda:n if (n:=field(ui).get("text")) in values else None,
                    "explicit pending-copy recovery did not preserve exact attempted visible text")
    save(ui,sink,recovered);tap_tab(ui,"Actual.md");mode(ui,"live",shown)
    selected(ui,pair);no_write(p,raw,original_stamp)
    history_empty(ui,run);no_write(p,raw,original_stamp)
    return recovered


def fence_injection(binary,run,reverse=True):
    run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+CLOSE.encode())
    raw,shown=fenced("placeholder"+EOL+"Tail"+EOL)
    proposed=shown.replace("placeholder",CLOSE,1)
    with host(binary,run/"native",raw,shown,extra=[sink]) as (ui,p,st):
        BD["seed_clipboard"](ui,sink,CLOSE);tap_tab(ui,"Actual.md");mode(ui,"live",shown)
        l=offset(ui,"placeholder");r=offset(ui,"placeholder",len("placeholder"));pair=[r,l] if reverse else [l,r]
        directed(ui,*pair);key(ui,"v",cmd=True)
        actual_node(ui,"live-pending");observation=pending_readonly(ui,shown)
        key(ui,"s",cmd=True);idle(ui);no_write(p,raw,st)
        screenshot(ui,run/"fence-paste-rejected.png")
        ui.tap("live-discard");until(lambda:not pending(ui),"pending fence attempt not discarded")
        display(ui,shown);selected(ui,pair);no_write(p,raw,st)
        BD["consume_seed"](ui,sink,CLOSE)
        # Independent second attempt with the same real clipboard seed, then
        # explicitly use recovery Copy (which intentionally changes clipboard).
        BD["seed_clipboard"](ui,sink,CLOSE);tap_tab(ui,"Actual.md");mode(ui,"live",shown)
        directed(ui,*pair);key(ui,"v",cmd=True)
        recovered=copy_attempt(ui,p,run,raw,shown,proposed,pair,sink,CLOSE,st)
        no_write(p,raw,st);mode(ui,"editor",raw);exact(p,raw)
        return dict(guarded_unintended_fence=True,pending_observation=observation,restored_direction=pair,prior_clipboard_preserved=True,attempt_recovered=recovered,no_history=True)


def cross_boundary(binary,run,action="Cut",reverse=True):
    run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"KEEP")
    raw,shown=fenced("CodeBody"+EOL+"Tail"+EOL)
    with host(binary,run/"native",raw,shown,extra=[sink]) as (ui,p,st):
        seed(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",shown)
        a=offset(ui,"Before",2);b=offset(ui,"CodeBody",4);pair=[b,a] if reverse else [a,b]
        directed(ui,*pair);selected(ui,pair);no_write(p,raw,st)
        if action=="Cut":key(ui,"x",cmd=True)
        elif action=="Paste":key(ui,"v",cmd=True)
        else:key(ui,action)
        if action=="Paste":
            until(lambda:node(ui,"live-pending"),"cross-code boundary Paste not guarded")
            observation=pending_readonly(ui,shown);key(ui,"s",cmd=True);idle(ui);no_write(p,raw,st)
            screenshot(ui,run/"cross-boundary-paste-pending.png")
            ui.tap("live-discard");until(lambda:not pending(ui),"discard did not clear guard")
        display(ui,shown);selected(ui,pair);no_pending(ui);key(ui,"s",cmd=True);idle(ui);no_write(p,raw,st)
        consume_seed(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",shown);selected(ui,pair)
        no_write(p,raw,st);history_empty(ui,run,"after-first-refusal-empty-history" if action=="Paste" else "empty-history");no_write(p,raw,st)
        evidence=dict(action=action,selection=pair,clipboard_preserved=True,canonical_unchanged=True,no_history=True)
        if action=="Paste":
            seed(ui,sink);tap_tab(ui,"Actual.md");mode(ui,"live",shown)
            directed(ui,*pair);selected(ui,pair);key(ui,"v",cmd=True)
            proposed=(shown.encode()[:a]+b"KEEP"+shown.encode()[b:]).decode()
            recovered=copy_attempt(ui,p,run,raw,shown,proposed,pair,sink,"KEEP",st)
            evidence.update(attempt_recovered=recovered,pending_observation=observation,restored_direction=pair)
        return evidence


def empty_body(binary,run):
    raw,shown=fenced(EOL)
    wanted,view=fenced("X"+EOL)
    with host(binary,run,raw,shown) as (ui,p,st):
        # The true empty source body is one physical blank line; body caret
        # precedes protected terminal EOL, not coincident immediate-close span.
        at=offset(ui,"Before"+EOL*2,len("Before"+EOL*2))
        pointer(ui,at);event(ui,type="type",text="X")
        display(ui,view);no_pending(ui);selected(ui,[at+1,at+1]);no_write(p,raw,st);save(ui,p,wanted)
        native_undo(ui,p,raw,shown,wanted,view,[at,at],[at+1,at+1])
        return dict(empty_body_active_target=True,fences_preserved=True)


def fallback(binary,run,which):
    if which=="immediate-close":
        raw=OPEN+EOL+CLOSE+EOL
    elif which=="unclosed":
        raw=OPEN+EOL+"unterminated literal"+EOL
    else:
        raw="  "+OPEN+EOL+"  indented literal"+EOL+"  "+CLOSE+EOL
    with host(binary,run,raw,raw,allow_raw=True) as (ui,p,st):
        hint=actual_node(ui,"live-source-hint")
        screenshot(ui,run/"explicit-raw-code-fallback.png")
        mode(ui,"editor",raw);mode(ui,"live",raw);no_write(p,raw,st)
        return dict(kind=which,explicit_raw=True,hint=hint.get("label"))


def mixed_fixture(body):
    raw,shown=fenced(body,after=EOL+"- [ ] Duplicate task"+EOL+"+ [ ] Duplicate task"+EOL)
    visible=shown.replace("- [ ] Duplicate task","Duplicate task",1).replace("+ [ ] Duplicate task","Duplicate task",1)
    raw_view=raw.replace("- [ ] Duplicate task","Duplicate task",1).replace("+ [ ] Duplicate task","Duplicate task",1)
    return raw,visible,raw_view


def marker_for(ui,run,raw,ordinal,name):
    rows=[i for i,s in enumerate(raw.splitlines()) if s.startswith(("- [ ] ","+ [ ] ","- [x] ","+ [x] "))]
    assert len(rows)==2
    at=offset(ui,"Duplicate task",0,ordinal);cx,cy,cw,ch=caret_at(ui,at)
    marker=actual_node(ui,f"live-task-{rows[ordinal]}")
    assert marker.get("role")=="checkbox",marker
    x,y,w,h=marker["rect"]
    assert abs(y+h*.5-(cy+ch*.5))<=max(h,ch)*.75 and x+w<=cx+3,("source-row checkbox not aligned to actual display row",marker,[cx,cy,cw,ch])
    im,p=H["image_rect"](ui,run,name,marker["rect"])
    _,ink=H["contrast_points"](im);assert len(ink)>=4,("actual checkbox lacks painted pixels",marker,p)
    return dict(key=marker["key"],rect=marker["rect"],actual_body_caret=[cx,cy,cw,ch],crop=p.name)


def mixed_rows(binary,run):
    body="first code"+EOL+"second code"+EOL+"third code"+EOL
    raw,shown,baseline_view=mixed_fixture(body)
    with host(binary,run,raw,shown,baseline_shown=baseline_view) as (ui,p,st):
        if BASELINE:
            a=marker_for(ui,run,raw,0,"baseline-first-task")
            b=marker_for(ui,run,raw,1,"baseline-second-task")
            obs=baseline_projection(ui,p,raw,shown,"first code",run,baseline_shown=baseline_view)
            return dict(**obs,baseline_real_task_rows=[a,b])
        first=marker_for(ui,run,raw,0,"projected-first-task")
        second=marker_for(ui,run,raw,1,"projected-second-task")
        assert first["key"]!=second["key"]
        x,y,w,h=second["rect"];event(ui,type="tap",x=x+w*.5,y=y+h*.5)
        toggled=raw.replace("+ [ ] Duplicate task","+ [x] Duplicate task",1)
        display(ui,shown);no_pending(ui);no_write(p,raw,st);save(ui,p,toggled)
        # Undo the checkbox (one ordinary canonical transaction).
        key(ui,"z",cmd=True);display(ui,shown);save(ui,p,raw)
        # Add actual internal newline before tasks: source physical row keys
        # shift by one although the fenced syntax remains hidden.
        at=offset(ui,"first code",len("first"));pointer(ui,at);key(ui,"Enter")
        inserted=raw.replace("first code","first"+EOL+" code",1)
        inserted_view=shown.replace("first code","first"+EOL+" code",1)
        display(ui,inserted_view);save(ui,p,inserted)
        a=marker_for(ui,run,inserted,0,"after-code-newline-first-task")
        b=marker_for(ui,run,inserted,1,"after-code-newline-second-task")
        assert a["key"]!=first["key"] and b["key"]!=second["key"]
        x,y,w,h=b["rect"];event(ui,type="tap",x=x+w*.5,y=y+h*.5)
        target=inserted.replace("+ [ ] Duplicate task","+ [x] Duplicate task",1)
        display(ui,inserted_view);save(ui,p,target);screenshot(ui,run/"correct-second-task-after-fence-edit.png")
        key(ui,"z",cmd=True);display(ui,inserted_view);save(ui,p,inserted)
        key(ui,"z",cmd=True);display(ui,shown);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);display(ui,inserted_view);save(ui,p,inserted)
        key(ui,"z",cmd=True,shift=True);display(ui,inserted_view);save(ui,p,target)
        mode(ui,"editor",target);exact(p,target)
        return dict(initial_physical_rows=[first,second],new_physical_rows=[a,b],only_second_task_changed=True)


def geometry(binary,run,dark=False):
    ascii_line="iiiiiiii WWWWWWWW"
    body=ascii_line+EOL
    if dark:body+=("Long code 中文 line repeated wrap text "*5+"最后")+EOL
    raw,shown=fenced(body,before=ascii_line+EOL*2)
    with host(binary,run,raw,shown,size=(620,720) if dark else SCREEN,scale=1.5 if dark else 1,
              theme="dark" if dark else "light",duration=300) as (ui,p,st):
        if dark:
            helper=runpy.run_path(str(HELPER_DIR/"verify-live-edit.py"))
            helper["set_product_dark"].__globals__.update({k:H[k] for k in ("Inspector","node","until","key","screenshot")})
            helper["set_product_dark"](ui);mode(ui,"live",shown)
        def widths(occ):
            starts=[offset(ui,ascii_line,0,occ),offset(ui,ascii_line,9,occ)]
            dimensions=[]
            for a in starts:
                x=caret_at(ui,a);y=caret_at(ui,a+8)
                assert abs(x[1]-y[1])<=2,("font witness span wrapped unexpectedly",x,y)
                dimensions.append(y[0]-x[0])
            return dimensions
        prose=widths(0);code=widths(1)
        assert prose[0]>0 and prose[1]>prose[0]*1.25,("proportional prose control not contrasting",prose)
        assert code[0]>0 and abs(code[0]-code[1])<=max(2.,code[0]*.05),("actual code glyph advances are not monospaced",code)
        # Pixel sample on a blank location to the right of both glyph runs;
        # code fill must appear in actual paint, not only rect metadata.
        c0=caret_at(ui,offset(ui,ascii_line,0,0));c1=caret_at(ui,offset(ui,ascii_line,0,1))
        x,y,w,h=node(ui,"live-viewport")["rect"]
        frame=run/"code-style-actual.png";screenshot(ui,frame)
        with Image.open(frame) as im:
            rgb=im.convert("RGB");sx=im.width/ui.size[0];sy=im.height/ui.size[1]
            if dark:assert abs(sx-1.5)<.06 and max(rgb.getpixel((rgb.width-24,rgb.height-50)))<100
            # Use actual input width and row centers, choose a point beyond the
            # measured code text width, away from scrollbar and language badge.
            ix,iy,iw,ih=field(ui)["rect"]
            px=min(ix+iw-44,x+w-44,max(c0[0],c1[0])+sum(prose)+sum(code)+20)
            assert px>max(c0[0],c1[0])+max(sum(prose),sum(code))+8,("no blank code/prose paint witness point",px,c0,c1)
            p0=rgb.getpixel((round(px*sx),round((c0[1]+c0[3]*.5)*sy)))
            p1=rgb.getpixel((round(px*sx),round((c1[1]+c1[3]*.5)*sy)))
            assert sum(abs(a-b) for a,b in zip(p0,p1))>=3,("native code background not visibly distinct",p0,p1)
        badge=language_badge(ui,run,2,"rust","font-witness")
        wrap=None
        if dark:
            start=offset(ui,"Long code 中文");end=offset(ui,"最后",2)
            a=caret_at(ui,start);ay=field(ui)["rect"][1]
            b=caret_at(ui,end);by=field(ui)["rect"][1]
            delta=(b[1]-by)-(a[1]-ay)
            assert delta>=a[3]*.9,("long native code row did not wrap under narrow viewport",a,b,delta)
            wrap=dict(start=a,end=b,relative_y=delta)
            screenshot(ui,run/"dark-narrow-code-wrap.png")
        no_write(p,raw,st)
        return dict(prose_widths=prose,code_widths=code,paper_pixel=p0,code_pixel=p1,badge=badge,dark=dark,wrap=wrap)


def atomic_replace(p,raw):
    temp=p.with_name("external.tmp");before=stamp(p)
    with temp.open("xb") as f:f.write(BOM+raw.encode());f.flush();os.fsync(f.fileno())
    os.replace(temp,p);after=stamp(p);assert before["inode"]!=after["inode"];exact(p,raw)
    return after


def history_snapshots(root):
    return {p.name:hashlib.sha256(p.read_bytes()).hexdigest()
            for p in (root/"host/state/history-v1").glob("revision-*.md")}


def detached_code_draft(root,raw):
    found=[]
    header=b"Nomder draft v2\n"
    for path in (root/"host/state/drafts").rglob("*.draft"):
        data=path.read_bytes();assert data.startswith(header),path
        body=data[len(header):];bom,caret=struct.unpack_from("<BI",body);fields=[];pos=5
        for _ in range(4):
            (n,)=struct.unpack_from("<I",body,pos);pos+=4
            fields.append(body[pos:pos+n]);pos+=n
        assert pos==len(body)
        original,hint,baseline,content=fields
        if content==raw.encode():
            assert (original,baseline,bom)==(b"",b"",1) and caret>0 and "Actual.md" in hint.decode()
            found.append(path)
    assert len(found)<=1
    return bool(found)


def external_code(binary,run,phase):
    raw,shown=fenced("中文 code"+EOL+"Tail"+EOL)
    newer,new_view=fenced("磁盘新版"+EOL+"New tail"+EOL,opener=TL*3+"python",closer=TL*4)
    latest,latest_view=fenced("更新磁盘版"+EOL,opener=BT*3+"txt",closer=BT*3)
    local=raw.replace("中文","中本地文",1);local_view=shown.replace("中文","中本地文",1)
    composed=shown.replace("中文","中候文",1);composed_raw=raw.replace("中文","中候文",1)
    recovery=phase in ("ime","ime-commit")
    if phase=="ime-no-recovery":
        run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
        root=run/"native";extra=[sink]
    else:
        root=run;extra=[]
    def notice(ui,value):
        return any(value in (n.get("text") or "") for n in ui.tree() if n.get("opacity",1)>.5)
    with host(binary,root,raw,shown,extra=extra,watching=True,autosave=recovery) as (ui,p,st):
        before_history=history_snapshots(root)
        if phase=="clean":
            fresh=atomic_replace(p,newer);display(ui,new_view)
            until(lambda:not node(ui,"external-conflict"),"clean newer code conflict should settle")
            language_badge(ui,root,2,"python","external-new-language")
            key(ui,"s",cmd=True);idle(ui);no_write(p,newer,fresh)
            mode(ui,"editor",newer);exact(p,newer)
            return dict(clean_reprojection=True,new_fence_and_language=True,no_overwrite=True)
        at=offset(ui,"中文",1);pointer(ui,at)
        if phase=="dirty":
            event(ui,type="type",text="本地");display(ui,local_view);no_write(p,raw,st)
        else:
            event(ui,type="ime",preedit="候",cursor=[3,3]);display(ui,composed);no_write(p,raw,st)
        fresh=atomic_replace(p,newer);actual_node(ui,"external-conflict")
        display(ui,local_view if phase=="dirty" else composed)
        key(ui,"s",cmd=True);idle(ui);no_write(p,newer,fresh)
        assert history_snapshots(root)==before_history
        screenshot(ui,run/"code-external-conflict.png")
        if phase=="dirty":
            ui.tap("conflict-reload");actual_node(ui,"conflict-confirm-reload")
            newest=atomic_replace(p,latest);ui.tap("conflict-confirm-reload")
            until(lambda:notice(ui,"Could not reload safely"),"unsafe reload with recovery unavailable")
            display(ui,local_view);actual_node(ui,"external-conflict");no_write(p,latest,newest)
            assert history_snapshots(root)==before_history
            return dict(dirty_code_retained=True,unsafe_reload_refused=True,newer_disk_never_overwritten=True)
        if phase=="ime":
            event(ui,type="ime",preedit="")
            display(ui,new_view);until(lambda:not node(ui,"external-conflict"),"clean canceled IME did not adopt newer code source")
            language_badge(ui,root,2,"python","ime-cancel-new-language")
            key(ui,"s",cmd=True);idle(ui);no_write(p,newer,fresh)
            # External disk replacement is a meaningful new version, not
            # an edit made by the canceled IME. Verify the exact two legitimate
            # snapshots and on-disk reason labels; no compose/duplicate/draft.
            hp=root/"host/state/history-v1"
            snapshots=[f.read_bytes() for f in hp.glob("revision-*.md")]
            assert len(snapshots)==2 and set(snapshots)=={BOM+raw.encode(),BOM+newer.encode()},snapshots
            assert any(b"Before external change" in i.read_bytes() and b"External update" in i.read_bytes() for i in hp.glob("index.*"))
            assert not detached_code_draft(root,composed_raw)
            assert not list((root/"host/state/drafts").rglob("*.draft"))
            screenshot(ui,run/"adopted-newer-code-no-ime-history.png")
            return dict(active_ime_cancel_no_overwrite=True,transition="adopted-newer",exact_external_history_only=True,
                        history_reasons=["Before external change","External update"])
        event(ui,type="ime",commit="候")
        if phase=="ime-no-recovery":
            actual_node(ui,"live-pending")
            until(lambda:notice(ui,"Local recovery is unavailable"),"missing recovery failure explanation")
            actual_node(ui,"external-conflict");no_write(p,newer,fresh)
            assert history_snapshots(root)==before_history
            screenshot(ui,run/"code-ime-recovery-refused.png")
            ui.tap("live-copy-pending");copied=clipboard_sink(ui,sink,composed)
            tap_tab(ui,"Actual.md");actual_node(ui,"live-pending");no_write(p,newer,fresh)
            ui.tap("live-discard");display(ui,new_view)
            until(lambda:not node(ui,"external-conflict"),"discard did not adopt newer code")
            no_write(p,newer,fresh)
            # The independent clipboard sink was intentionally edited/saved;
            # its own legitimate history must not be mistaken for history of
            # the rejected code commit. Check original revisions and exact
            # forbidden source snapshot, not total history across both tabs.
            now=history_snapshots(root)
            assert all(now.get(k)==v for k,v in before_history.items())
            forbidden={hashlib.sha256(composed_raw.encode()).hexdigest(),
                       hashlib.sha256(BOM+composed_raw.encode()).hexdigest()}
            assert not (forbidden & set(now.values()))
            return dict(local_commit_refused=True,actual_attempt_copied=copied,discard_adopts_newer=True)
        assert phase=="ime-commit"
        display(ui,composed);actual_node(ui,"external-conflict");no_pending(ui)
        time.sleep(2);no_write(p,newer,fresh);key(ui,"s",cmd=True);idle(ui);no_write(p,newer,fresh)
        assert history_snapshots(root)==before_history
        until(lambda:detached_code_draft(root,composed_raw),"exact original-fence detached draft not persisted")
        screenshot(ui,run/"code-ime-commit-retained.png")
        ui.tap("conflict-reload");actual_node(ui,"conflict-confirm-reload")
        newest=atomic_replace(p,latest);ui.tap("conflict-confirm-reload")
        display(ui,latest_view);until(lambda:not node(ui,"external-conflict"),"reload did not adopt latest")
        no_write(p,latest,newest)
        return dict(exact_original_fence_detached_draft=True,commit_retained_locally=True,external_never_overwritten=True,reload_latest=True)


def boundary_affinity(binary,run):
    """Both visible body edges map inside the certified fence, not its tokens."""
    raw,shown=fenced("First"+EOL+"Last"+EOL)
    with host(binary,run,raw,shown) as (ui,p,st):
        a=offset(ui,"First");b=offset(ui,"Last",len("Last"))
        pointer(ui,a);event(ui,type="type",text="L")
        start_raw=raw.replace("First","LFirst",1);start_view=shown.replace("First","LFirst",1)
        display(ui,start_view);selected(ui,[a+1,a+1]);no_write(p,raw,st);save(ui,p,start_raw)
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,[a,a]);save(ui,p,raw)
        pointer(ui,b);event(ui,type="type",text="R")
        end_raw=raw.replace("Last","LastR",1);end_view=shown.replace("Last","LastR",1)
        display(ui,end_view);selected(ui,[b+1,b+1]);save(ui,p,end_raw)
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,[b,b]);save(ui,p,raw)
        reset=stamp(p)
        # Deletion crossing either protected fence must not remove fence or
        # adjacent prose. Exact original source, no pending hidden mutation.
        for action,at in (("Backspace",a),("Delete",b)):
            pointer(ui,at);key(ui,action);display(ui,shown);selected(ui,[at,at])
            no_pending(ui);key(ui,"s",cmd=True);idle(ui);no_write(p,raw,reset)
        screenshot(ui,run/"exact-code-body-edge-guards.png")
        mode(ui,"editor",raw);exact(p,raw)
        return dict(first_body_byte_affinity=True,last_body_byte_before_terminal_eol=True,fence_boundary_delete_refused=True)


def code_tabs(binary,run):
    run.mkdir();other=run/"Other.md"
    raw,shown=fenced("AlphaBeta"+EOL+"Gamma"+EOL)
    other.write_bytes(BOM+raw.encode());other_stamp=stamp(other)
    expected,view=fenced("Alpha"+EOL+"Beta"+EOL+"Gamma"+EOL)
    with host(binary,run/"native",raw,shown,extra=[other]) as (ui,p,st):
        tb=tap_tab(ui,"Other.md");mode(ui,"live",shown)
        at=offset(ui,"AlphaBeta",len("Alpha"));pointer(ui,at);selected(ui,[at,at])
        tap_tab(ui,"Actual.md");mode(ui,"live",shown)
        l=offset(ui,"AlphaBeta",1);r=offset(ui,"Gamma",2);pair=[r,l]
        directed(ui,*pair);selected(ui,pair)
        # Actual paced tab switch followed by native Enter; independent tabs
        # have identical source, but different selection and document identity.
        ui.rpc("input",{"events":[dict(t=0,type="tap",key=tb),dict(t=.25,type="key",name="Enter")]},timeout=30)
        idle(ui);display(ui,shown);no_pending(ui);no_write(other,raw,other_stamp);no_write(p,raw,st)
        assert not field(ui).get("focused") and node(ui,tb).get("focused"),"tab header focus was not retained"
        screenshot(ui,run/"actual-code-queued-tab-focus.png")
        mode(ui,"live",shown);selected(ui,[at,at])
        pointer(ui,at);selected(ui,[at,at]);key(ui,"Enter")
        display(ui,view);no_pending(ui);save(ui,other,expected)
        assert stamp(other)!=other_stamp;no_write(p,raw,st)
        caret=offset(ui,"Beta");selected(ui,[caret,caret])
        tap_tab(ui,"Actual.md");mode(ui,"live",shown);selected(ui,pair);no_write(p,raw,st)
        tap_tab(ui,"Other.md");mode(ui,"live",view);selected(ui,[caret,caret])
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,[at,at]);save(ui,other,raw)
        no_write(p,raw,st)
        return dict(real_queued_tab_switch=True,canonical_other_tab_only=True,stale_callback_not_injected=True)

def replace_scope(binary,run):
    raw,shown=fenced("Alpha"+EOL)
    changed=raw.replace("rust","python",1)
    with host(binary,run,raw,shown) as (ui,p,st):
        mode(ui,"editor",raw)
        key(ui,"h",cmd=True)
        until(lambda:node(ui,"replace-row"),"Source Replace row missing")
        ui.tap("find");event(ui,type="type",text="rust")
        ui.tap("replace-input");event(ui,type="type",text="python")
        before=actual_node(ui,"replace-all")
        mode(ui,"live",shown)
        assert node(ui,"find") and not node(ui,"replace-row") and not node(ui,"replace-all")
        go=actual_node(ui,"live-replace-source")
        key(ui,"s",cmd=True);idle(ui);no_write(p,raw,st)
        screenshot(ui,run/"replace-unavailable-in-live.png")
        ui.tap(go["key"])
        display(ui,raw);actual_node(ui,"replace-row")
        ui.tap("replace-all");display(ui,changed);save(ui,p,changed)
        ui.tap("input");key(ui,"z",cmd=True);display(ui,raw);save(ui,p,raw)
        mode(ui,"split",raw);key(ui,"h",cmd=True);actual_node(ui,"replace-row")
        ui.tap("replace-all");display(ui,changed);save(ui,p,changed)
        ui.tap("input");key(ui,"z",cmd=True);display(ui,raw);save(ui,p,raw)
        mode(ui,"live",shown);exact(p,raw)
        return dict(actual_find_retained=True,raw_replace_button_before=before["key"],no_live_source_mutation=True,explicit_source_and_split_replace=True)


def incoming_crlf(binary,run):
    raw,shown=fenced("AlphaBeta"+EOL)
    with host(binary,run,raw,shown) as (ui,p,st):
        at=offset(ui,"AlphaBeta",5);pointer(ui,at)
        payload="one"+EOL+"二"
        wanted=raw.replace("AlphaBeta","Alpha"+payload+"Beta",1)
        view=shown.replace("AlphaBeta","Alpha"+payload+"Beta",1)
        # Real native inspector clipboard event: controlled CRLF payload enters
        # the same paste hook as the platform, not direct model writes.
        event(ui,type="paste",text=payload);display(ui,view)
        assert field(ui)["text"]==view
        after=at+len(payload.encode());selected(ui,[after,after]);save(ui,p,wanted)
        native_undo(ui,p,raw,shown,wanted,view,[at,at],[after,after])
        return dict(exact_supplied_crlf=True,source_and_visible_exact=True)


def syntax_colors(binary,run,dark=False):
    run.mkdir();line='let answer = 42; let message = "hello";'
    result={}
    for lang in ("rust","RS","AUTO","plain","nomder-unknown-language"):
        raw,shown=fenced(line+EOL,opener=BT*4+lang)
        with host(binary,run/lang,raw,shown,theme="dark" if dark else "light") as (ui,p,st):
            if dark:
                helper=runpy.run_path(str(HELPER_DIR/"verify-live-edit.py"))
                helper["set_product_dark"].__globals__.update({k:H[k] for k in ("Inspector","node","until","key","screenshot")})
                helper["set_product_dark"](ui);mode(ui,"live",shown)
            a=caret_at(ui,offset(ui,line));b=caret_at(ui,offset(ui,line,len(line)))
            assert abs(a[1]-b[1])<=2 and b[0]>a[0]
            walk(ui,0);idle(ui)
            im,png=H["image_rect"](ui,run/lang,"code-syntax-pixels",[a[0],a[1],b[0]-a[0],a[3]])
            _,ink=H["contrast_points"](im,threshold=32)
            assert len(ink)>20,"code body lacks actual text pixels"
            rgb=im.convert("RGB")
            colored=[rgb.getpixel(xy) for xy in ink if max(rgb.getpixel(xy))-min(rgb.getpixel(xy))>=24]
            badge=language_badge(ui,run/lang,2,lang,"language")
            no_write(p,raw,st)
            mode(ui,"editor",raw);exact(p,raw)
            result[lang]=dict(visible_text=line,ink=len(ink),colored=len(colored),badge=badge,crop=png.name)
    plain=max(result["plain"]["colored"],result["nomder-unknown-language"]["colored"])
    for lang in ("rust","RS","AUTO"):
        assert result[lang]["colored"]>plain+20,(lang,result)
    assert abs(result["plain"]["colored"]-result["nomder-unknown-language"]["colored"])<=10,result
    return dict(dark=dark,languages=result,known_alias_case_native_color=True,explicit_auto_color=True,unknown_plain_native_mono=True)


def empty_eof(binary,run,trailing=False):
    b=BT*3
    raw=b+"rust"+EOL+("Alpha"+EOL if trailing else "")+EOL+b
    shown="Alpha"+EOL if trailing else ""
    undo=raw[:raw.rfind(EOL)]+ "新"+raw[raw.rfind(EOL):]
    with host(binary,run,raw,shown) as (ui,p,st):
        at=len(shown.encode());pointer(ui,at);selected(ui,[at,at])
        screenshot(ui,run/"actual-empty-eof-code-row.png")
        event(ui,type="type",text="新");display(ui,shown+"新");no_pending(ui)
        save(ui,p,undo);native_undo(ui,p,raw,shown,undo,shown+"新",[at,at],[at+3,at+3])
        return dict(trailing_authored_blank_row=trailing,exact_fences=True,native_empty_caret=True)


def cut_all_body(binary,run):
    run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    raw,shown=fenced("Alpha"+EOL+"Beta"+EOL)
    # Whole fence removed: Before and After keep their authored blank separators.
    removed="Before"+EOL*2+EOL*2+"After"+EOL
    removed_view=removed
    with host(binary,run/"native",raw,shown,extra=[sink]) as (ui,p,st):
        a=offset(ui,"Alpha");b=offset(ui,"Beta",4)
        directed(ui,b,a);selected(ui,[b,a]);key(ui,"x",cmd=True)
        # #172: #145 requires removing the entire fence when all visible body
        # text is selected, so Cut leaves only the surrounding Before/After.
        display(ui,removed_view);selected(ui,[a,a]);no_pending(ui)
        save(ui,p,removed)
        screenshot(ui,run/"whole-body-cut-removed-code-block.png")
        copied=clipboard_sink(ui,sink,"Alpha"+EOL+"Beta")
        tap_tab(ui,"Actual.md");mode(ui,"live",removed_view);selected(ui,[a,a])
        key(ui,"z",cmd=True);display(ui,shown);selected(ui,[b,a]);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);display(ui,removed_view);selected(ui,[a,a]);save(ui,p,removed)
        return dict(exact_whole_fence_removed_after_cut=True,copied_only_body=copied,one_undo_redo=True)


BASELINES={
    "C01-backtick":lambda b,o:projection(b,o,False),
    "C01-tilde":lambda b,o:projection(b,o,True),
    "C06-mixed-rows":mixed_rows,
}
CASES=dict(BASELINES,**{
    "C02-enter-tab":typing_commands,
    "C03-copy-cut-paste-forward":lambda b,o:clipboard_code(b,o,False),
    "C03-copy-cut-paste-reverse":lambda b,o:clipboard_code(b,o,True),
    "C04-ime":ime_code,
    "C04-mixed-eol":mixed_eol,
    "C04-body-boundary-affinity":boundary_affinity,
    "C04-code-tab-isolation":code_tabs,
    "C05-fence-injection":fence_injection,
    "C05-fence-injection-forward":lambda b,o:fence_injection(b,o,False),
    "C05-cross-cut-forward":lambda b,o:cross_boundary(b,o,"Cut",False),
    "C05-cross-cut-reverse":lambda b,o:cross_boundary(b,o,"Cut",True),
    "C05-cross-delete":lambda b,o:cross_boundary(b,o,"Delete",True),
    "C05-cross-paste":lambda b,o:cross_boundary(b,o,"Paste",True),
    "C05-cross-paste-forward":lambda b,o:cross_boundary(b,o,"Paste",False),
    "C07-empty-body":empty_body,
    "C07-zero-line-fallback":lambda b,o:fallback(b,o,"immediate-close"),
    "C07-unclosed-fallback":lambda b,o:fallback(b,o,"unclosed"),
    "C07-indented-fallback":lambda b,o:fallback(b,o,"indented"),
    "C08-native-style":lambda b,o:geometry(b,o,False),
    "C08-dark-narrow-wrap":lambda b,o:geometry(b,o,True),
    "C09-external-clean":lambda b,o:external_code(b,o,"clean"),
    "C09-external-dirty":lambda b,o:external_code(b,o,"dirty"),
    "C09-external-ime":lambda b,o:external_code(b,o,"ime"),
    "C09-external-ime-commit":lambda b,o:external_code(b,o,"ime-commit"),
    "C09-external-ime-no-recovery":lambda b,o:external_code(b,o,"ime-no-recovery"),
    "C10-explicit-replace-scope":replace_scope,
    "C10-exact-crlf-paste":incoming_crlf,
    "C08-code-syntax-light":lambda b,o:syntax_colors(b,o,False),
    "C08-code-syntax-dark":lambda b,o:syntax_colors(b,o,True),
    "C07-empty-eof":lambda b,o:empty_eof(b,o,False),
    "C07-trailing-blank-eof":lambda b,o:empty_eof(b,o,True),
    "C07-cut-all-body":cut_all_body,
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
    names=args.case or list(BASELINES if BASELINE else CASES)
    if BASELINE:assert set(names)<=set(BASELINES),"baseline only measures certified raw-vs-projected syntax"
    result=dict(binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),baseline=BASELINE,cases={},failures={},complete_acceptance=False)
    for name in names:
        try:result["cases"][name]=CASES[name](binary,out/name)
        except Exception as e:
            import traceback
            result["failures"][name]=dict(error=repr(e),traceback=traceback.format_exc())
            print("FAIL",name,repr(e),flush=True)
        else:print(name,result["cases"][name].get("baseline_observation","PASS"),flush=True)
        (out/"partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    result["complete_acceptance"]=not BASELINE and set(result["cases"])==set(CASES) and not result["failures"]
    if BASELINE:result["verified_red"]=[k for k,v in result["cases"].items() if v.get("baseline_observation")=="RAW_FENCE_VISIBLE" and v.get("verified_fixture")]
    (out/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    print(json.dumps(dict(observed=len(result["cases"]),failures=len(result["failures"]),complete_acceptance=result["complete_acceptance"])))
    raise SystemExit(1 if result["failures"] else 0)


if __name__=="__main__":main()
