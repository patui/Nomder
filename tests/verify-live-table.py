#!/usr/bin/env python3
"""W3b real native regular table cell acceptance (synthetic source only)."""
import argparse,hashlib,json,runpy,time,traceback
from pathlib import Path
from PIL import Image
EOL="\r\n";BOM=b"\xef\xbb\xbf"
TABLE="| Same | Same |"+EOL+"| :--- | ---: |"+EOL+"| Same | Same |"+EOL
H={}
def fixture(table=TABLE,after=EOL+"After"+EOL,before="Before"+EOL*2):
    return before+table+after,before+(EOL if table.endswith(EOL) else "\n" if table.endswith("\n") else "")+after,len(before.encode())
def call(name,*args,**kwargs):return H[name](*args,**kwargs)
def key(ui,k,**mods):return call("key",ui,k,**mods)
def event(ui,**kw):return call("event",ui,**kw)
def node(ui,k):return call("node",ui,k)
def until(f,m,seconds=12):return call("until",f,m,seconds=seconds)
def screen(ui,p):return call("screenshot",ui,p)
def ck(start,r,c):return f"live-table-cell-{start}-{r}-{c}"
def ik(start,r,c):return ck(start,r,c)+"-input"
def grid(ui,start,rows,cols):
    t=call("actual_node",ui,f"live-table-{start}");assert t.get("role")=="table",t
    rects=[]
    for r in range(rows):
        band=call("actual_node",ui,f"live-table-row-{start}-{r}");assert band.get("role")=="row",band
        line=[]
        for c in range(cols):
            n=call("actual_node",ui,ck(start,r,c));want="columnheader" if r==0 else "cell"
            assert n.get("role")==want,(n,want)
            line.append(n["rect"])
        rects.append(line)
    actual=[n for n in ui.tree() if (n.get("key") or "").startswith(f"live-table-cell-{start}-") and n.get("role") in ("cell","columnheader") and n.get("opacity",1)>.5]
    assert len(actual)==rows*cols,(len(actual),rows,cols)
    for r,rr in enumerate(rects):
        for c,(x,y,w,h) in enumerate(rr):
            assert w>0 and h>0 and abs(x-rects[0][c][0])<=2 and abs(w-rects[0][c][2])<=2,(rects,r,c)
            if c:
                assert abs(y-rr[0][1])<=2 and abs(h-rr[0][3])<=2,(rects,r,c)
                assert x>=rr[c-1][0]+rr[c-1][2]-2,(rects,r,c)
            if r: assert y>=max(v[1]+v[3] for v in rects[r-1])-2,(rects,r,c)
    return {"table":t["rect"],"cells":rects,"rows":rows,"columns":cols}
def painted_cell(ui,run,start,r,c,name):
    # Inspect actual framebuffer ink inside a nonactive native cell, inset
    # from border/caret. Semantic nodes alone don't prove actual glyphs.
    x,y,w,h=call("actual_node",ui,ck(start,r,c))["rect"]
    assert w>8 and h>8
    g=H["bind"].__globals__["H"]
    crop,path=g["image_rect"](ui,run,name,[x+3,y+3,w-6,h-6])
    bg,ink=g["contrast_points"](crop,threshold=55)
    assert len(ink)>=10,(name,path,len(ink),bg)
    xx,yy=zip(*ink);span=[max(xx)-min(xx)+1,max(yy)-min(yy)+1]
    assert span[0]>=3 and span[1]>=3,(name,span)
    return dict(crop=path.name,pixels=len(ink),span=span,rect=[x,y,w,h])
def cell(ui,start,row,col,text=None,focused=True):
    iid=ik(start,row,col)
    def check():
        n=node(ui,iid)
        return n if n and (not focused or n.get("focused")) and (text is None or n.get("text")==text) else None
    return until(check,f"real native active cell missing/focus/text {iid} {text!r}")
def activate(ui,start,row,col,value):
    target=call("actual_node",ui,ck(start,row,col));x,y,w,h=target["rect"]
    # Actual pointer inside the chosen physical cell, not the duplicate label.
    event(ui,type="tap",x=x+w/2,y=y+h/2)
    n=cell(ui,start,row,col,value);assert not call("field",ui).get("focused"),"outer input stole cell focus"
    return n
def selected(ui,start,r,c,sel):
    return until(lambda:n if (n:=node(ui,ik(start,r,c))) and n.get("focused") and n.get("selection")==sel else None,f"cell selection mismatch {sel}")
def select_all(ui,start,r,c,value,reverse=False):
    # Actual directed keyboard selection: no byte offset injection.
    if reverse:
        key(ui,"End",cmd=True);key(ui,"Home",cmd=True,shift=True);sel=[len(value.encode()),0]
    else:
        key(ui,"Home",cmd=True);key(ui,"End",cmd=True,shift=True);sel=[0,len(value.encode())]
    selected(ui,start,r,c,sel)
    return sel
def pointer_select_all(ui,start,r,c,value,reverse):
    # Use real adjacent caret geometry to keep the mouse-down inside the
    # owning input. A terminal right-aligned caret may sit on its edge.
    n=len(value.encode());assert len(value)==n and n>=2
    first,last=(n,0) if reverse else (0,n)
    def caret(at):
        key(ui,"Home",cmd=True)
        for _ in range(at):key(ui,"Right")
        selected(ui,start,r,c,[at,at])
        return until(lambda:(node(ui,ik(start,r,c)) or {}).get("caret"),"active child has no native caret")
    g0,g1,gn1,gn=caret(0),caret(1),caret(n-1),caret(n)
    field_rect=node(ui,ik(start,r,c))["rect"]
    left=(g0[0]+.18*(g1[0]-g0[0]),g0[1]+g0[3]*.5)
    right=(gn1[0]+.82*(gn[0]-gn1[0]),gn[1]+gn[3]*.5)
    a,b=(right,left) if reverse else (left,right)
    x,y,w,h=field_rect
    assert all(x<=xx<x+w and y<=yy<y+h for xx,yy in (a,b)),(field_rect,a,b)
    # Actual exact single-click proof of both endpoints before the drag.
    time.sleep(.60);event(ui,type="tap",x=a[0],y=a[1]);selected(ui,start,r,c,[first,first])
    time.sleep(.60);event(ui,type="tap",x=b[0],y=b[1]);selected(ui,start,r,c,[last,last])
    time.sleep(.60)
    ui.rpc("input",{"events":[dict(t=0,type="move",x=a[0],y=a[1]),
        dict(t=.05,type="down",x=a[0],y=a[1]),
        dict(t=.15,type="move",x=(a[0]+b[0])/2,y=(a[1]+b[1])/2),
        dict(t=.35,type="move",x=b[0],y=b[1]),
        dict(t=.5,type="up",x=b[0],y=b[1])]},timeout=30)
    sel=[first,last];selected(ui,start,r,c,sel)
    return sel,dict(points=[a,b],native_carets=[g0,g1,gn1,gn],actual_input_rect=field_rect)
def cell_end(ui,start,r,c,value):
    key(ui,"End",cmd=True);return selected(ui,start,r,c,[len(value.encode())]*2)
def cell_label_contains(ui,start,r,c,text):
    def yes():
        n=node(ui,ck(start,r,c));ch=node(ui,ik(start,r,c))
        return (n if n and text in (n.get("label") or n.get("text") or "") else ch if ch and ch.get("text")==text else None)
    return until(yes,f"actual table cell did not reflect {text!r}")
def ensure_no_pending(ui):assert not node(ui,"live-pending") and not node(ui,"live-pending-cell")
def duplicate(binary,run,reverse):
    raw,shown,start=fixture()
    # Exact authored target is last duplicate body cell, not first header.
    expected=raw.replace("| Same | Same |"+EOL+EOL+"After","| Same | 中文🙂 |"+EOL+EOL+"After",1)
    assert expected!=raw
    with call("host",binary,run,raw,shown) as (ui,p,st):
        g=grid(ui,start,2,2);ink=[painted_cell(ui,run,start,0,0,"painted-header"),painted_cell(ui,run,start,1,1,"painted-duplicate-body")];activate(ui,start,1,1,"Same")
        s,drag=pointer_select_all(ui,start,1,1,"Same",reverse);event(ui,type="paste",text="中文🙂")
        cell(ui,start,1,1,"中文🙂");selected(ui,start,1,1,[10,10]);ensure_no_pending(ui);call("display",ui,shown)
        call("no_write",p,raw,st);call("save",ui,p,expected);screen(ui,run/"actual-edited-duplicate-cell.png")
        key(ui,"z",cmd=True);cell(ui,start,1,1,"Same");selected(ui,start,1,1,s);call("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell(ui,start,1,1,"中文🙂");selected(ui,start,1,1,[10,10]);call("save",ui,p,expected)
        call("mode",ui,"editor",expected);call("exact",p,expected)
        call("mode",ui,"live",shown);cell_label_contains(ui,start,1,1,"中文🙂")
        grid(ui,start,2,2)
        return dict(grid=g,direction=s,pointer_drag=drag,painted_cells=ink,changed_only_body_col1=True,one_undo_redo=True,exact_mode_switch=True)
def typed_key_sequence(binary,run):
    raw,shown,start=fixture()
    def source_for(value):return raw.replace("| Same | Same |"+EOL*2+"After","| Same | "+value+" |"+EOL*2+"After",1)
    with call("host",binary,run,raw,shown) as (ui,p,st):
        activate(ui,start,1,1,"Same");s=select_all(ui,start,1,1,"Same",True)
        # Rune script.rs type sends one Key::Text per Unicode scalar; require
        # all three canonical source transactions rather than pretend a paste.
        event(ui,type="type",text="中文🙂");cell(ui,start,1,1,"中文🙂")
        call("save",ui,p,source_for("中文🙂"))
        for val,sel in [("中文",[6,6]),("中",[3,3]),("Same",s)]:
            key(ui,"z",cmd=True);cell(ui,start,1,1,val);selected(ui,start,1,1,sel);call("save",ui,p,source_for(val))
        for val,sel in [("中",[3,3]),("中文",[6,6]),("中文🙂",[10,10])]:
            key(ui,"z",cmd=True,shift=True);cell(ui,start,1,1,val);selected(ui,start,1,1,sel);call("save",ui,p,source_for(val))
        call("mode",ui,"editor",source_for("中文🙂"));call("exact",p,source_for("中文🙂"))
        return dict(native_scalar_key_transactions=3,exact_reverse_selection=s,three_undo_redo=True)

def empty(binary,run):
    table="| A | B | C |"+EOL+"| --- | --- | --- |"+EOL+"| 中文 |  | |"+EOL
    raw,shown,start=fixture(table)
    e1=raw.replace("| 中文 |  | |","| 中文 |  one | |",1)
    e2=raw.replace("| 中文 |  | |","| 中文 |  one two| |",1)
    e3=e2.replace("| 中文 |  one two| |","| 中文 |  one two| 尾|",1)
    with call("host",binary,run,raw,shown) as (ui,p,st):
        g=grid(ui,start,2,3);activate(ui,start,0,1,"B");key(ui,"Enter");cell(ui,start,1,1,"")
        selected(ui,start,1,1,[0,0]);event(ui,type="type",text="one ")
        cell(ui,start,1,1,"one ");selected(ui,start,1,1,[4,4]);call("save",ui,p,e1)
        event(ui,type="type",text="two");cell(ui,start,1,1,"one two");call("save",ui,p,e2)
        key(ui,"Tab");cell(ui,start,1,2,"");event(ui,type="type",text="尾")
        cell(ui,start,1,2,"尾");call("save",ui,p,e3);key(ui,"Tab",shift=True)
        cell(ui,start,1,1,"one two");screen(ui,run/"actual-empty-and-trivia.png")
        call("mode",ui,"editor",e3);call("exact",p,e3)
        return dict(real_initial_empty_cells=g,one_space_can_be_typed=True,original_space_bytes_retained=True,tab_shift_tab=True)
def header_eof(binary,run):
    raw="| Header | Header |\n| --- | --- |";shown=""
    changed="| Header | Last |\n| --- | --- |"
    with call("host",binary,run,raw,shown) as (ui,p,st):
        g=grid(ui,0,1,2);key(ui,"Enter");cell(ui,0,0,0,"Header");key(ui,"Tab");cell(ui,0,0,1,"Header")
        select_all(ui,0,0,1,"Header");event(ui,type="paste",text="Last");cell(ui,0,0,1,"Last");call("save",ui,p,changed)
        key(ui,"z",cmd=True);cell(ui,0,0,1,"Header");call("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell(ui,0,0,1,"Last");call("save",ui,p,changed)
        call("mode",ui,"editor",changed);call("exact",p,changed)
        return dict(grid=g,only_header_exact_no_eol=True)
def ime(binary,run):
    tab="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | Tail |"+EOL
    raw,shown,start=fixture(tab);wanted=raw.replace("中文","中好文",1)
    with call("host",binary,run,raw,shown,autosave=True) as (ui,p,st):
        activate(ui,start,1,0,"中文");key(ui,"Home",cmd=True);key(ui,"Right");selected(ui,start,1,0,[3,3])
        event(ui,type="ime",preedit="好",cursor=[3,3]);until(lambda:(node(ui,ik(start,1,0)) or {}).get("text")=="中好文","nested native preedit not shown")
        time.sleep(1.5);call("no_write",p,raw,st);screen(ui,run/"cell-ime-preedit.png")
        event(ui,type="ime",preedit="");cell(ui,start,1,0,"中文");selected(ui,start,1,0,[3,3]);call("no_write",p,raw,st)
        event(ui,type="ime",preedit="好",cursor=[3,3]);event(ui,type="ime",commit="好")
        cell(ui,start,1,0,"中好文");selected(ui,start,1,0,[6,6]);call("save",ui,p,wanted)
        key(ui,"z",cmd=True);cell(ui,start,1,0,"中文");selected(ui,start,1,0,[3,3]);call("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell(ui,start,1,0,"中好文");call("save",ui,p,wanted)
        call("mode",ui,"editor",wanted);call("exact",p,wanted)
        return dict(actual_child_ime=True,preedit_and_cancel_no_write=True,one_commit_undo_redo=True)
def ime_guards(binary,run):
    run.mkdir();sink=run/"Seed.md";sink.write_bytes(BOM+b"KEEP")
    tab="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | Tail |"+EOL
    raw,shown,start=fixture(tab);want=raw.replace("中文","中好文",1)
    with call("host",binary,run/"native",raw,shown,extra=[sink],autosave=True)as(ui,p,st):
        call("seed",ui,sink);call("tap_tab",ui,"Actual.md");call("mode",ui,"live",shown)
        activate(ui,start,1,0,"中文");key(ui,"Home",cmd=True);key(ui,"Right");selected(ui,start,1,0,[3,3])
        event(ui,type="ime",preedit="候",cursor=[3,3]);cell(ui,start,1,0,"中候文")
        # Clipboard, select-all, save, taboo parent navigation & toolbar
        # shortcuts must not redirect to the protected anchor while composing.
        for char in ("a","c","x","v","s"):
            key(ui,char,cmd=True);cell(ui,start,1,0,"中候文");call("no_write",p,raw,st);ensure_no_pending(ui)
        for cmd,mods in (("Tab",{}),("Tab",{"ctrl":True}),("F6",{}),("F6",{"shift":True})):
            key(ui,cmd,**mods);cell(ui,start,1,0,"中候文");call("no_write",p,raw,st)
        event(ui,type="paste",text="unsafe|pipe");cell(ui,start,1,0,"中候文");call("no_write",p,raw,st)
        screen(ui,run/"protected-child-preedit.png")
        event(ui,type="ime",preedit="");cell(ui,start,1,0,"中文");selected(ui,start,1,0,[3,3])
        call("consume_seed",ui,sink);call("exact",sink,"KEEP")
        call("tap_tab",ui,"Actual.md");call("mode",ui,"live",shown)
        cell(ui,start,1,0,"中文");selected(ui,start,1,0,[3,3]);call("no_write",p,raw,st)
        event(ui,type="ime",preedit="好",cursor=[3,3]);cell(ui,start,1,0,"中好文")
        # Actual pointer press in the preceding ordinary native text (not a
        # source/model setter). Rune normally finishes its active composition
        # before pointer actions, so the only legal edit is the child commit.
        main=call("field",ui);x,y,w,h=main["rect"]
        event(ui,type="tap",x=x+5,y=y+10);call("idle",ui)
        until(lambda:call("field",ui).get("focused"),"real main focus should follow native composition finish")
        call("display",ui,shown);call("save",ui,p,want);ensure_no_pending(ui)
        call("idle",ui);until(lambda:not node(ui,ik(start,1,0)),"child should unmount after actual parent pointer")
        screen(ui,run/"actual-parent-click-after-child-commit.png")
        key(ui,"z",cmd=True);cell(ui,start,1,0,"中文");selected(ui,start,1,0,[3,3]);call("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell(ui,start,1,0,"中好文");call("save",ui,p,want)
        call("mode",ui,"editor",want);call("exact",p,want)
        return dict(clipboard_and_focus_shortcuts_guarded=True,actual_parent_click_committed_only_child=True,exact_source=True,canonical_undo_redo_after_pointer=True)

def ime_reflowed_parent_click(binary,run):
    raw,shown,start=fixture()
    payload="候选文本"*16
    expected=raw.replace("| Same | Same |"+EOL*2+"After","| Same"+payload+" | Same |"+EOL*2+"After",1)
    with call("host",binary,run,raw,shown,size=(900,720)) as (ui,p,st):
        # Actual caret of a real ordinary glyph after the table, before the
        # child mounts. The only intervening object is the actual measured
        # table; use its real layout displacement, not a line-height guess.
        # The generic old walk helper taps the input's overall center,
        # which can legitimately hit the nested table. Focus actual prose,
        # then use native key navigation without another center click.
        main=call("field",ui);x,y,w,h=main["rect"]
        event(ui,type="tap",x=x+5,y=y+10)
        until(lambda:call("field",ui).get("focused"),"actual main must own baseline caret")
        offset=call("offset",ui,"After",1)
        key(ui,"Home",cmd=True);call("selected",ui,[0,0]);current=0
        while current<offset:
            key(ui,"Right");sel=call("field",ui).get("selection")
            assert sel and sel[0]==sel[1] and current<sel[1]<=offset,(sel,current,offset)
            current=sel[1]
        caret=until(lambda:call("field",ui).get("caret"),"actual native After caret missing")
        before=grid(ui,start,2,2)["table"]
        activate(ui,start,1,0,"Same");cell_end(ui,start,1,0,"Same");event(ui,type="ime",preedit=payload,cursor=[len(payload.encode())]*2)
        cell(ui,start,1,0,"Same"+payload);call("idle",ui)
        during=grid(ui,start,2,2)["table"]
        delta=(during[1]+during[3])-(before[1]+before[3])
        assert delta>5,(before,during)
        x,y,w,h=caret;point=[x+w*.2,y+delta+h*.5]
        vx,vy,vw,vh=call("actual_node",ui,"live-viewport")["rect"]
        assert vx<point[0]<vx+vw and vy<point[1]<vy+vh,(point,[vx,vy,vw,vh])
        screen(ui,run/"real-preedit-table-reflow.png")
        event(ui,type="tap",x=point[0],y=point[1])
        until(lambda:call("field",ui).get("focused"),"single after-table pointer did not finish child and focus main")
        call("selected",ui,[offset,offset]);call("save",ui,p,expected)
        call("idle",ui);until(lambda:not node(ui,ik(start,1,0)),"old native child remained")
        screen(ui,run/"real-main-hit-after-reflow.png")
        call("mode",ui,"editor",expected)
        src_at=expected.encode().find(b"After")+1;call("selected",ui,[src_at,src_at]);call("exact",p,expected)
        call("mode",ui,"live",shown);key(ui,"z",cmd=True);cell(ui,start,1,0,"Same");selected(ui,start,1,0,[4,4]);call("save",ui,p,raw)
        return dict(actual_table_bounds_before=before,during=during,height_displacement=delta,real_mouse_hit=point,visible_selection=offset,source_selection=src_at,exact_child_commit_and_undo=True)

def guard(binary,run):
    run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    seed_sink=run/"Seed.md";seed_sink.write_bytes(BOM+b"KEEP")
    raw,shown,start=fixture()
    with call("host",binary,run/"native",raw,shown,extra=[seed_sink,sink]) as (ui,p,st):
        call("seed",ui,seed_sink);call("tap_tab",ui,"Actual.md");call("mode",ui,"live",shown)
        # Copy/Paste across embedded objects are still protected. Conversely
        # #148 lets a certified whole-document Cut carry full widget Markdown.
        key(ui,"a",cmd=True);call("selected",ui,[0,len(shown.encode())])
        for shortcut in ("c","v"):
            key(ui,shortcut,cmd=True);call("display",ui,shown);call("no_write",p,raw,st);ensure_no_pending(ui)
        call("consume_seed",ui,seed_sink);call("exact",seed_sink,"KEEP")
        call("tap_tab",ui,"Actual.md");call("mode",ui,"live",shown);call("no_write",p,raw,st)
        for action in ("Cut","Backspace","Delete"):
            key(ui,"a",cmd=True);selection=[0,len(shown.encode())];call("selected",ui,selection)
            if action=="Cut":key(ui,"x",cmd=True)
            else:key(ui,action)
            call("display",ui,"");call("selected",ui,[0,0]);ensure_no_pending(ui);call("save",ui,p,"")
            if action=="Cut":
                call("clipboard_sink",ui,sink,raw)
                key(ui,"z",cmd=True);call("display",ui,"target:"+EOL);call("save",ui,sink,"target:"+EOL)
                call("tap_tab",ui,"Actual.md");call("mode",ui,"live","")
            key(ui,"z",cmd=True);call("display",ui,shown);call("selected",ui,selection);call("save",ui,p,raw)
            key(ui,"z",cmd=True,shift=True);call("display",ui,"");call("save",ui,p,"")
            key(ui,"z",cmd=True);call("display",ui,shown);call("save",ui,p,raw)
        st=call("stamp",p)
        activate(ui,start,1,1,"Same");select_all(ui,start,1,1,"Same")
        event(ui,type="paste",text="unsafe|pipe"+EOL+"line")
        call("actual_node",ui,"live-pending-cell");call("no_write",p,raw,st)
        key(ui,"s",cmd=True);call("no_write",p,raw,st)
        screen(ui,run/"actual-refused-cell-attempt.png")
        ui.tap("live-cell-copy-pending");copied=call("clipboard_sink",ui,sink,"unsafe|pipe"+EOL+"line",seed_text="target:")
        call("tap_tab",ui,"Actual.md");call("actual_node",ui,"live-pending-cell")
        ui.tap("live-cell-discard");cell(ui,start,1,1,"Same");ensure_no_pending(ui);call("no_write",p,raw,st)
        return dict(protected_outer_copy_paste=True,whole_document_widget_cut_exact=True,cut_backspace_delete_undo_redo=True,clipboard_seed_retained=True,attempt_copied=copied,original_exact=True)
def clipboard(binary,run,reverse):
    run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    raw,shown,start=fixture()
    cut=raw.replace("| Same | Same |"+EOL+EOL+"After","| Same |  |"+EOL+EOL+"After",1)
    with call("host",binary,run/"native",raw,shown,extra=[sink]) as (ui,p,st):
        activate(ui,start,1,1,"Same");sel=select_all(ui,start,1,1,"Same",reverse)
        key(ui,"c",cmd=True);selected(ui,start,1,1,sel);call("no_write",p,raw,st)
        copied=call("clipboard_sink",ui,sink,"Same");key(ui,"z",cmd=True);call("display",ui,"target:"+EOL);call("save",ui,sink,"target:"+EOL)
        # A change of active document must not route keys into the old source.
        call("tap_tab",ui,"Actual.md");call("mode",ui,"live",shown)
        cell(ui,start,1,1,"Same");selected(ui,start,1,1,sel)
        key(ui,"x",cmd=True)
        cell(ui,start,1,1,"");selected(ui,start,1,1,[0,0]);call("no_write",p,raw,st);call("save",ui,p,cut)
        copied_cut=call("clipboard_sink",ui,sink,"Same");assert copied_cut==copied
        call("tap_tab",ui,"Actual.md");call("mode",ui,"live",shown)
        cell(ui,start,1,1,"");selected(ui,start,1,1,[0,0]);key(ui,"v",cmd=True);cell(ui,start,1,1,"Same");call("save",ui,p,raw)
        key(ui,"z",cmd=True);cell(ui,start,1,1,"");call("save",ui,p,cut)
        key(ui,"z",cmd=True);cell(ui,start,1,1,"Same");selected(ui,start,1,1,sel);call("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell(ui,start,1,1,"");call("save",ui,p,cut)
        key(ui,"z",cmd=True,shift=True);cell(ui,start,1,1,"Same");call("save",ui,p,raw)
        call("mode",ui,"editor",raw);call("exact",p,raw);call("exact",sink,copied_cut)
        return dict(direction=sel,copy_and_cut_exact=copied,canonical_two_undo_redo=True,other_tab_exact=True)
def scroll_and_focus(binary,run):
    before="\n\n".join(f"Paragraph {i:02d} — words for the real viewport" for i in range(34))+"\n\n"
    table="| Head | Two |\n| --- | --- |\n| End | Same |\n"
    after="\nTail after the object\n"+"\n\n".join(f"Final {i:02d}" for i in range(16))+"\n"
    raw,shown,start=fixture(table,after,before)
    # The helper preserves physical BOM, and the source fixture is LF.
    expected=raw.replace("| End | Same |","| End | SameX |",1)
    with call("host",binary,run,raw,shown,size=(900,650)) as (ui,p,st):
        f=call("actual_node",ui,"live-viewport");x,y,w,h=f["rect"]
        target=ck(start,1,1);observed=[]
        def in_view():
            t=node(ui,target)
            if t:
                tx,ty,tw,th=t["rect"];observed.append(t["rect"])
                return t if ty>=y+5 and ty+th<=y+h-5 else None
            return None
        assert not in_view(),"table unexpectedly visible before scrolling"
        for _ in range(25):
            event(ui,type="wheel",x=x+w*.75,y=y+h*.62,dy=-510,precise=True);call("idle",ui)
            if in_view():break
        assert in_view(),("native grid did not scroll into viewport",observed[-10:])
        g=grid(ui,start,2,2);activate(ui,start,1,1,"Same")
        fields=[n for n in ui.tree() if (n.get("key") or "").startswith(f"live-table-cell-{start}-") and n.get("key").endswith("-input")]
        assert len(fields)==1 and fields[0].get("focused"),fields
        cell_end(ui,start,1,1,"Same")
        event(ui,type="type",text="X");cell(ui,start,1,1,"SameX");call("save",ui,p,expected)
        key(ui,"Tab");until(lambda:call("field",ui).get("focused"),"Tab past the real final cell lost main focus")
        selected_key=node(ui,ik(start,1,1))
        if selected_key:assert not selected_key.get("focused") and selected_key.get("selection") is None,selected_key
        call("idle",ui);until(lambda:not node(ui,ik(start,1,1)),"old native child remained after settled Tab transfer")
        screen(ui,run/"native-grid-after-scroll.png")
        # Independently observe actual canonical Undo, not a local cell edit.
        key(ui,"z",cmd=True);cell_label_contains(ui,start,1,1,"Same");call("save",ui,p,raw)
        call("mode",ui,"editor",raw);call("exact",p,raw)
        return dict(actual_viewport_scroll=True,geometry=g,exact_one_active_native_cell=True,tab_at_edge_returns_main=True)

def multiple(binary,run):
    before="Before"+EOL*2;raw=before+TABLE+EOL+TABLE+EOL+"After"+EOL
    shown=before+EOL+EOL+EOL+EOL+"After"+EOL
    start1=len(before.encode());start2=start1+len((TABLE+EOL).encode())
    target=raw[:start2]+raw[start2:].replace("| Same | Same |"+EOL+EOL+"After","| Same | Other |"+EOL+EOL+"After",1)
    assert target!=raw
    with call("host",binary,run,raw,shown) as (ui,p,st):
        g1=grid(ui,start1,2,2);g2=grid(ui,start2,2,2)
        activate(ui,start2,1,1,"Same");select_all(ui,start2,1,1,"Same")
        event(ui,type="type",text="Other");cell(ui,start2,1,1,"Other");call("save",ui,p,target)
        call("mode",ui,"editor",target);call("exact",p,target)
        return dict(first=g1,second=g2,second_exact_identity=True)
def mixed_geometry(binary,run,dark):
    mark="~~~"
    before="Before"+EOL*2+mark+"rust"+EOL+"let count = 42;"+EOL+mark+EOL*2
    table="| A | B |"+EOL+"| :--- | ---: |"+EOL+"| "+("Long wrapped 中文 text "*10)+"| Same |"+EOL
    after=EOL+"- [ ] Duplicate task"+EOL+"+ [ ] Duplicate task"+EOL
    raw,_,start=fixture(table,after,before)
    shown="Before"+EOL*2+"let count = 42;"+EOL*4+"Duplicate task"+EOL+"Duplicate task"+EOL
    scale=1.5 if dark else 1
    with call("host",binary,run,raw,shown,size=(1120,860),scale=scale,theme="dark" if dark else "light",duration=300) as (ui,p,st):
        if dark:
            helper=runpy.run_path(str(HELPER_DIR/"verify-live-edit.py"))
            code=H["bind"].__globals__["H"]
            helper["set_product_dark"].__globals__.update({k:code[k] for k in ("Inspector","node","until","key","screenshot")})
            helper["set_product_dark"](ui);call("mode",ui,"live",shown)
        wide=grid(ui,start,2,2);ink=painted_cell(ui,run,start,0,1,"painted-header-on-theme")
        if dark:
            ack=ui.rpc("window.resize",{"width":620,"height":720,"awaitFrame":True},timeout=25)
            assert ack.get("presented") and ack["width"]==620 and ack["height"]==720
            ui.size=(620,720);call("idle",ui)
            narrow=grid(ui,start,2,2)
            assert narrow["table"][2]<wide["table"][2] and narrow["table"][3]>wide["table"][3],(wide,narrow)
        else:narrow=None
        # Real grid after code, tasks after table. Cell edit changes row layout.
        activate(ui,start,1,1,"Same");cell_end(ui,start,1,1,"Same");event(ui,type="type",text="X");cell(ui,start,1,1,"SameX")
        changed=raw.replace("| Same |"+EOL,"| SameX |"+EOL,1);grid(ui,start,2,2);call("save",ui,p,changed)
        key(ui,"Escape");call("display",ui,shown)
        # Native outer caret navigation via actual focused field; do not tap
        # its middle where a table widget may receive the click instead.
        def task_rect(i):
            needle="Duplicate task";off=call("offset",ui,needle,0,i)
            key(ui,"Home",cmd=True);call("selected",ui,[0,0]);cur=0
            while cur<off:
                key(ui,"Right");q=call("field",ui).get("selection");assert q and q[0]==q[1] and cur<q[1]<=off,(q,off);cur=q[1]
            a=until(lambda:call("field",ui).get("caret"),"actual task caret after table")
            source_rows=[i for i,l in enumerate(changed.splitlines()) if l.startswith(("- [ ] ","+ [ ] "))]
            n=call("actual_node",ui,f"live-task-{source_rows[i]}");x,y,w,h=n["rect"]
            assert abs(y+h/2-(a[1]+a[3]/2))<=max(h,a[3])*.75 and x+w<=a[0]+3,(n,a)
            return n["key"],n["rect"],a
        first,second=task_rect(0),task_rect(1)
        x,y,w,h=second[1];event(ui,type="tap",x=x+w/2,y=y+h/2)
        checked=changed.replace("+ [ ] Duplicate task","+ [x] Duplicate task",1)
        call("save",ui,p,checked);screen(ui,run/"actual-second-task-after-table-edit.png")
        key(ui,"z",cmd=True);call("save",ui,p,changed)
        call("mode",ui,"editor",changed);call("exact",p,changed)
        return dict(wide=wide,narrow=narrow,painted_theme_header=ink,second_task=second,first_task=first,exact_only_second=True)
def native_pipe(binary,run,*,surrounded=False):
    # Emphasis in a sibling and a literal escaped pipe in an editable cell.
    table="| A | B |"+EOL+"| --- | --- |"+EOL+"| **bold** | a\\|b |"+EOL
    if surrounded:
        table=table.replace(r"**bold** | a\|b",r"a\|b | Peer")
        raw,shown,start=fixture(table);column=0
    else:
        raw,shown,start=fixture(table,before="",after="");column=1
    with call("host",binary,run,raw,shown) as (ui,p,st):
        geometry=grid(ui,start,2,2);assert not node(ui,"live-source-hint")
        activate(ui,start,1,column,"a|b");select_all(ui,start,1,column,"a|b")
        call("no_write",p,raw,st);event(ui,type="paste",text="left|right")
        cell(ui,start,1,column,"left|right");ensure_no_pending(ui)
        want=raw.replace(r"a\|b",r"left\|right")
        call("save",ui,p,want)
        key(ui,"z",cmd=True);cell(ui,start,1,column,"a|b");call("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell(ui,start,1,column,"left|right");call("save",ui,p,want)
        screen(ui,run/"native-escaped-pipe.png")
        return dict(native_grid=geometry,original_exact=True,escaped_paste_exact=True,undo_redo=True)
def external(binary,run,phase):
    table="| A | B |"+EOL+"| --- | --- |"+EOL+"| 中文 | Tail |"+EOL
    raw,shown,start=fixture(table);newer=raw.replace("中文","新版磁盘",1);latest=newer.replace("新版磁盘","更新磁盘版",1)
    local=raw.replace("中文","中本地文",1);composed=raw.replace("中文","中候文",1)
    recovery=phase in ("ime-cancel","ime-commit")
    if phase=="ime-no-recovery":
        run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n");root=run/"native";extra=[sink]
    else:root=run;extra=[]
    with call("host",binary,root,raw,shown,extra=extra,watching=True,autosave=recovery) as (ui,p,st):
        before=call("history_snapshots",root);activate(ui,start,1,0,"中文");key(ui,"Home",cmd=True);key(ui,"Right");selected(ui,start,1,0,[3,3])
        if phase=="clean":
            fresh=call("atomic_replace",p,newer);cell_label_contains(ui,start,1,0,"新版磁盘")
            until(lambda:not node(ui,"external-conflict"),"clean table external reload");call("no_write",p,newer,fresh)
            call("mode",ui,"editor",newer);call("exact",p,newer)
            return dict(clean_external_table_adopted=True)
        if phase=="dirty":
            event(ui,type="type",text="本地");cell(ui,start,1,0,"中本地文")
        else:
            event(ui,type="ime",preedit="候",cursor=[3,3]);until(lambda:(node(ui,ik(start,1,0)) or {}).get("text")=="中候文","preedit actual")
        call("no_write",p,raw,st);fresh=call("atomic_replace",p,newer);call("actual_node",ui,"external-conflict");call("no_write",p,newer,fresh)
        if phase=="dirty":
            cell(ui,start,1,0,"中本地文");key(ui,"s",cmd=True);call("idle",ui);call("no_write",p,newer,fresh)
            assert call("history_snapshots",root)==before
            return dict(dirty_cell_conflict_no_overwrite=True)
        if phase=="ime-cancel":
            event(ui,type="ime",preedit="");cell_label_contains(ui,start,1,0,"新版磁盘")
            until(lambda:not node(ui,"external-conflict"),"canceled cell IME did not adopt external file")
            call("no_write",p,newer,fresh)
            snapshots=[x.read_bytes() for x in (root/"host/state/history-v1").glob("revision-*.md")]
            assert len(snapshots)==2 and set(snapshots)=={BOM+raw.encode(),BOM+newer.encode()}
            return dict(ime_cancel_adopts_exact_external=True)
        event(ui,type="ime",commit="候")
        if phase=="ime-no-recovery":
            call("actual_node",ui,"live-pending-cell");call("no_write",p,newer,fresh)
            assert call("history_snapshots",root)==before
            ui.tap("live-cell-copy-pending");copied=call("clipboard_sink",ui,sink,"中候文")
            call("tap_tab",ui,"Actual.md");call("actual_node",ui,"live-pending-cell");ui.tap("live-cell-discard")
            cell_label_contains(ui,start,1,0,"新版磁盘");until(lambda:not node(ui,"external-conflict"),"discarded table attempt did not adopt disk")
            call("no_write",p,newer,fresh)
            return dict(attempted_cell_copied=copied,refused_without_recovery=True)
        assert phase=="ime-commit";cell(ui,start,1,0,"中候文");call("actual_node",ui,"external-conflict");ensure_no_pending(ui)
        time.sleep(2);call("no_write",p,newer,fresh);assert call("history_snapshots",root)==before
        until(lambda:call("detached_code_draft",root,composed),"exact canonical detached recovery draft absent")
        ui.tap("conflict-reload");call("actual_node",ui,"conflict-confirm-reload")
        fresh2=call("atomic_replace",p,latest);ui.tap("conflict-confirm-reload")
        cell_label_contains(ui,start,1,0,"更新磁盘版");until(lambda:not node(ui,"external-conflict"),"latest external table not adopted")
        call("no_write",p,latest,fresh2)
        return dict(exact_canonical_cell_recovery=True,newer_never_overwritten=True)

def external_over_budget_discard(binary,run):
    raw,shown,start=fixture()
    newer=("External replacement; never interpret this text using the old table range.\n"*3800)
    assert len(newer.encode())>256*1024
    with call("host",binary,run,raw,shown,watching=True,duration=300) as (ui,p,st):
        activate(ui,start,1,1,"Same");select_all(ui,start,1,1,"Same")
        event(ui,type="paste",text="bad|separator"+EOL+"line")
        call("actual_node",ui,"live-pending-cell");call("no_write",p,raw,st)
        fresh=call("atomic_replace",p,newer);call("actual_node",ui,"external-conflict")
        call("actual_node",ui,"live-pending-cell");call("no_write",p,newer,fresh)
        key(ui,"s",cmd=True);call("no_write",p,newer,fresh)
        ui.tap("mode-editor");call("actual_node",ui,"live-pending-cell");call("no_write",p,newer,fresh)
        screen(ui,run/"actual-pending-external-over-budget.png")
        ui.tap("live-cell-discard")
        until(lambda:not node(ui,"live-pending-cell") and not node(ui,"external-conflict"),
              "discard did not safely adopt over-budget external replacement",seconds=25)
        call("display",ui,newer);call("no_write",p,newer,fresh);call("exact",p,newer)
        assert not node(ui,"live-table-hint")
        mode_live=node(ui,"mode-live")
        assert not mode_live or mode_live.get("disabled"),mode_live
        for snap in (run/"host/state/history-v1").glob("revision-*.md"):
            assert snap.read_bytes() in (BOM+raw.encode(),BOM+newer.encode()),snap
        screen(ui,run/"actual-adopted-over-budget-source.png")
        return dict(external_bytes=len(newer.encode()),pending_and_save_protected=True,discard_adopted_exact_Source=True,no_old_table_mapping=True)

def existing_selected_drag(binary,run,with_cell):
    # W3b may intercept parent presses only while the native child owns input.
    # Rune disables its legacy selected-text drag on the mere presence of that
    # interception, independent of its return value. A previously selected word
    # must still attempt the existing protected move, not become a new selection.
    if with_cell:
        raw,shown,start=fixture(before="Alpha Beta Gamma"+EOL*2,after=EOL+"Tail here"+EOL)
    else:
        raw=shown="Alpha Beta Gamma"+EOL*2+"Tail here"+EOL
    with call("host",binary,run,raw,shown) as (ui,p,st):
        if with_cell:
            activate(ui,start,1,1,"Same");key(ui,"Escape")
            until(lambda:call("field",ui).get("focused"),"parent focus after leaving cell")
            until(lambda:not node(ui,ik(start,1,1)),"retired cell input still mounted")
        # Click the first actual line (not the full field's midpoint, which
        # could hit a table), then use only real native keys to locate carets.
        x,y,w,h=call("field",ui)["rect"];event(ui,type="tap",x=x+5,y=y+10)
        until(lambda:call("field",ui).get("focused"),"real main focus for selected drag")
        def caret(at):
            key(ui,"Home",cmd=True);call("selected",ui,[0,0])
            for _ in range(at):key(ui,"Right")
            call("selected",ui,[at,at])
            return until(lambda:call("field",ui).get("caret"),"actual main caret")
        lo=call("offset",ui,"Beta");hi=lo+4
        a,b,c=caret(lo+1),caret(lo+2),caret(call("offset",ui,"Gamma",5))
        origin=((a[0]+b[0])/2,a[1]+a[3]*.5);dest=(c[0]+c[2]*.2,c[1]+c[3]*.5)
        assert all(x<=xx<x+w and y<=yy<y+h for xx,yy in (origin,dest)),(origin,dest,[x,y,w,h])
        caret(lo)
        for _ in range(hi-lo):key(ui,"Right",shift=True)
        call("selected",ui,[lo,hi]);screen(ui,run/"selected-before-native-drag.png")
        time.sleep(.60)
        ui.rpc("input",{"events":[dict(t=0,type="move",x=origin[0],y=origin[1]),
          dict(t=.06,type="down",x=origin[0],y=origin[1]),
          dict(t=.24,type="move",x=(origin[0]+dest[0])/2,y=(origin[1]+dest[1])/2),
          dict(t=.45,type="move",x=dest[0],y=dest[1]),
          dict(t=.65,type="up",x=dest[0],y=dest[1])]},timeout=30)
        call("actual_node",ui,"live-pending");call("display",ui,shown)
        # Existing strict source transaction deliberately rejects this
        # unproven compound move. Discard and Undo must not write anything.
        call("no_write",p,raw,st);screen(ui,run/"actual-protected-selected-drag.png")
        ui.tap("live-discard");call("display",ui,shown)
        # Discard is synchronous in the source model, but the real renderer
        # retains its departing notice briefly at decreasing opacity.
        # Preserve samples and require actual disappearance, not time alone.
        initial=time.monotonic()
        samples=[]
        def observation():
            pending=node(ui,"live-pending")
            samples.append(dict(elapsed_ms=(time.monotonic()-initial)*1000,exists=bool(pending),
                                opacity=pending.get("opacity") if pending else None,
                                focused=call("field",ui).get("focused")))
            (run/"discard-settlement.json").write_text(json.dumps(samples,indent=2)+"\n")
            return not pending and not node(ui,"live-pending-cell")
        until(observation,"protected drag Discard did not settle")
        ensure_no_pending(ui)
        key(ui,"z",cmd=True);call("display",ui,shown);call("no_write",p,raw,st)
        call("history_empty",ui,run);call("mode",ui,"editor",raw);call("exact",p,raw)
        return dict(after_actual_cell_exit=with_cell,native_selected_move_path_restored=True,
                    native_points=[origin,dest],original_selection=[lo,hi],
                    protected_move_source_and_history_unchanged=True)

def main():
    global H,HELPER_DIR
    p=argparse.ArgumentParser();p.add_argument("binary",type=Path);p.add_argument("output",type=Path);p.add_argument("--helper-dir",type=Path,required=True);p.add_argument("--case",action="append")
    a=p.parse_args();binary=a.binary.resolve();out=a.output.resolve();out.mkdir(parents=True,exist_ok=False);HELPER_DIR=a.helper_dir
    H=runpy.run_path(str(a.helper_dir/"verify-live-code.py"));H["bind"].__globals__["HELPER_DIR"]=a.helper_dir;H["bind"](a.helper_dir)
    cases={"T01-duplicate-forward":lambda b,r:duplicate(b,r,False),"T01-duplicate-reverse":lambda b,r:duplicate(b,r,True),
           "T01-native-scalar-sequence":typed_key_sequence,"T02-empty-and-space":empty,"T02-header-eof":header_eof,"T03-ime":ime,"T03-ime-owner-guards":ime_guards,"T03-ime-reflowed-parent-click":ime_reflowed_parent_click,"T04-protected-anchor-and-paste":guard,
           "T04-clipboard-forward":lambda b,r:clipboard(b,r,False),"T04-clipboard-reverse":lambda b,r:clipboard(b,r,True),
           "T05-identical-tables":multiple,"T05-scroll-and-focus":scroll_and_focus,"T06-mixed-code-and-task":lambda b,r:mixed_geometry(b,r,False),
           "T06-dark-narrow-resize":lambda b,r:mixed_geometry(b,r,True),"T07-native-escaped-pipe":native_pipe,"T08-external-over-budget-discard":external_over_budget_discard,
           **{f"T08-external-{k}":lambda b,r,k=k:external(b,r,k) for k in ("clean","dirty","ime-cancel","ime-commit","ime-no-recovery")},
           "T09-existing-selected-drag":lambda b,r:existing_selected_drag(b,r,False),
           "T09-after-cell-selected-drag":lambda b,r:existing_selected_drag(b,r,True)}
    if a.case:cases={k:cases[k] for k in a.case}
    result={"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"cases":{},"failures":{}}
    for name,fn in cases.items():
        try:result["cases"][name]=fn(binary,out/name)
        except Exception as exc:result["failures"][name]={"error":repr(exc),"traceback":traceback.format_exc()};print("FAIL",name,repr(exc),flush=True)
        else:print(name,"PASS",flush=True)
        (out/"partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    result["complete_acceptance"]=not result["failures"] and len(result["cases"])==len(cases)
    (out/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    raise SystemExit(0 if result["complete_acceptance"] else 1)
if __name__=="__main__":main()
