#!/usr/bin/env python3
"""W3b2b real native rich cell replay, synthetic source only.
Do not run against a candidate to establish baseline. Exact disk witnesses,
real framebuffer, keyboard/pointer/IME and native clipboard renderer routes.
"""
import argparse,hashlib,json,runpy,time,traceback
from pathlib import Path
EOL="\r\n";BOM=b"\xef\xbb\xbf";H={};T={};S={}
def c(n,*a,**kw):return H[n](*a,**kw)
def t(n,*a,**kw):return T[n](*a,**kw)
def s(n,*a,**kw):return S[n](*a,**kw)
def bind(d):
    global H,T,S
    H=runpy.run_path(str(d/"verify-live-code.py"));H["bind"].__globals__["HELPER_DIR"]=d;H["bind"](d)
    T=runpy.run_path(str(d/"verify-live-table.py"));T["call"].__globals__["H"]=H
    S=runpy.run_path(str(d/"verify-live-table-structure.py"));S["c"].__globals__.update(H=H,T=T)
def node(ui,k):return c("node",ui,k)
def key(ui,k,**mods):return c("key",ui,k,**mods)
def evt(ui,**kw):return c("event",ui,**kw)
def actual(ui,k):return c("actual_node",ui,k)
def screen(ui,run,name):return c("screenshot",ui,run/(name+".png"))
def raw_table(rows,headers=("A","B"),alignment=None):
    if alignment is None:alignment=["---"]*len(headers)
    return "".join("| "+" | ".join(row)+" |"+EOL for row in (headers,alignment,*rows))
def fixture(body,peer="Peer"):
    return t("fixture",raw_table([(body,peer)]))
def expect(raw,old,new):
    assert raw.count(old)==1,(old,raw)
    return raw.replace(old,new,1)
def focus(ui,start,value,row=1,col=0):
    t("activate",ui,start,row,col,value)
    return t("cell",ui,start,row,col,value)
def select(ui,start,value,anchor,focus,row=1,col=0):
    # Scalar fixture positions -> actual native directed UTF8 selection; key
    # navigation only. No byte offsets injected via inspector.
    key(ui,"Home",cmd=True)
    for _ in range(anchor):key(ui,"Right")
    for _ in range(abs(focus-anchor)):key(ui,"Right" if focus>anchor else "Left",shift=True)
    pos=[len(value[:i].encode()) for i in (anchor,focus)]
    t("selected",ui,start,row,col,pos)
    return pos
def end(ui,start,value,row=1,col=0):
    return t("cell_end",ui,start,row,col,value)
def save(ui,p,raw):return c("save",ui,p,raw)
def clean(ui):return t("ensure_no_pending",ui)
def undo_redo(ui,p,start,old,new,raw,want,sel_before,sel_after,row=1,col=0):
    key(ui,"z",cmd=True);t("cell",ui,start,row,col,old);t("selected",ui,start,row,col,sel_before);save(ui,p,raw)
    key(ui,"z",cmd=True,shift=True);t("cell",ui,start,row,col,new);t("selected",ui,start,row,col,sel_after);save(ui,p,want)
    c("mode",ui,"editor",want);c("exact",p,want)
def baseline(binary,run):
    authored="**中文😀** *italics* ~~gone~~ `code` [Label](https://example.invalid)"
    raw,shown,start=fixture(authored)
    with c("host",binary,run,raw,raw,allow_raw=True) as (ui,p,st):
        # Preview must parse this exact fixture as real table. No 'missing
        # native grid' red if parser never recognized Markdown table.
        c("mode",ui,"preview");c("until",lambda:any(n.get("role")=="table" and n["rect"][2]>0 for n in ui.tree()),"actual Preview table absent")
        screen(ui,run,"actual-preview-table")
        c("mode",ui,"live",raw);c("idle",ui)
        c("until",lambda:not any((n.get("key")or"").startswith("live-table-cell-") for n in ui.tree()),"baseline already native")
        actual(ui,"live-source-hint")
        c("display",ui,raw)
        # Actual raw input remains responsive, and old source stays exact.
        at=c("offset",ui,"中文",1);point=c("pointer",ui,at);c("selected",ui,[at,at]);evt(ui,type="type",text="Q")
        want=expect(raw,"中文","中Q文");c("display",ui,want);save(ui,p,want)
        screen(ui,run,"actual-old-raw-table-edit")
        key(ui,"z",cmd=True);c("display",ui,raw);save(ui,p,raw)
        return dict(baseline_gap="RICH_TABLE_RAW_SOURCE_FALLBACK",actual_pointer=point,actual_preview_table=True,old_edit_undo=True)
def capture_ink(ui,run,start,row,col,name,active=False):
    # Cell interior, not the border/caret. In active capture move native caret
    # to terminal end; sample glyph box inset from that endpoint where possible.
    x,y,w,h=actual(ui,t("ck",start,row,col))["rect"]
    g=H["bind"].__globals__["H"];left=x+7;right=x+w-7
    if active:
        caret=t("cell",ui,start,row,col)["caret"]
        assert caret and left+6<caret[0]<right+2,(name,caret,[left,right])
        # Exclude terminal caret entirely. Both plain and styled active
        # controls are independently measured, not a focus-state diff.
        right=min(right,caret[0]-1.5)
    im,path=g["image_rect"](ui,run,name,[left,y+4,right-left,h-8])
    bg,ink=g["contrast_points"](im,threshold=44);assert len(ink)>18,(name,bg,len(ink),path)
    left=min(x for x,y in ink);right=max(x for x,y in ink);top=min(y for x,y in ink);bottom=max(y for x,y in ink)
    norm=sorted((x-left,y-top)for x,y in ink)
    # Colors separate hyperlink from ordinary glyphs; actual crop stores full
    # pixel evidence. No fake rendered screenshots or inspector-only proof.
    rgb=im.convert("RGB")
    chroma=sum(1 for xx,yy in ink if max(rgb.getpixel((xx,yy)))-min(rgb.getpixel((xx,yy)))>=35)
    return dict(crop=path.name,pixels=len(ink),box=[right-left+1,bottom-top+1],shape_sha=hashlib.sha256(str(norm).encode()).hexdigest(),chroma=chroma)
def actual_theme(ui,run,theme,shown):
    # The host CLI's theme is not the product Appearance setting. Explicit
    # native controls followed by actual framebuffer luma establish theme.
    if theme=="dark":
        ui.tap("more");ui.tap("settings")
        c("until",lambda:c("node",ui,"settings-dark"),"Appearance dark setting absent")
        ui.tap("settings-dark");ui.tap("settings-back");c("mode",ui,"live",shown);c("idle",ui)
    from PIL import Image
    from statistics import median
    shot=run/("actual-product-"+theme+"-theme.png");c("screenshot",ui,shot)
    with Image.open(shot)as image:
        im=image.convert("RGB");w,h=im.size
        # Lower viewport area contains actual background. Sample a grid, not
        # a single lucky pixel, away from the chrome/bottom status text.
        vals=[sum(im.getpixel((x,y)))/3 for y in range(int(.66*h),int(.91*h),max(1,h//64))for x in range(int(.1*w),int(.9*w),max(1,w//64))]
    luma=median(vals)
    assert (luma<100 if theme=="dark" else luma>180),("actual product theme not presented",theme,luma)
    return luma

def styles(binary,run,theme):
    word="WWiiMMll"
    authored=["**"+word+"**","*"+word+"*","~~"+word+"~~","`"+word+"`","["+word+"](https://example.invalid)"]
    table=raw_table([(word,a)for a in authored])
    raw,shown,start=t("fixture",table)
    with c("host",binary,run,raw,shown,theme=theme,size=(1120,900),duration=300)as(ui,p,st):
        theme_luma=actual_theme(ui,run,theme,shown)
        grid=t("grid",ui,start,6,2);results=[]
        labs=[]
        for i,a in enumerate(authored,1):
            label=actual(ui,t("ck",start,i,1)).get("label")or""
            assert word in label and a not in label,(label,a)
            labs.append(label)
            plain=capture_ink(ui,run,start,i,0,f"{i}-plain")
            fmt=capture_ink(ui,run,start,i,1,f"{i}-static-style")
            assert plain["shape_sha"]!=fmt["shape_sha"] or plain["chroma"]!=fmt["chroma"],("no actual styled glyph distinction",i,plain,fmt)
            if i==1:assert fmt["pixels"]>plain["pixels"],("bold not denser",plain,fmt)
            if i==3:assert fmt["pixels"]>plain["pixels"],("strike not painted",plain,fmt)
            if i==5:assert fmt["chroma"]>plain["chroma"],("link has no visible role color",plain,fmt)
            focus(ui,start,word,row=i,col=0);end(ui,start,word,row=i,col=0)
            active_plain=capture_ink(ui,run,start,i,0,f"{i}-active-plain",active=True)
            focus(ui,start,word,row=i,col=1);end(ui,start,word,row=i,col=1)
            active=capture_ink(ui,run,start,i,1,f"{i}-active-style",active=True)
            assert active_plain["shape_sha"]!=active["shape_sha"] or active_plain["chroma"]!=active["chroma"],("no actual active styling difference",i,active_plain,active)
            if i in (1,3):assert active["pixels"]>active_plain["pixels"],("active bold/strike not painted",i,active_plain,active)
            if i==5:assert active["chroma"]>active_plain["chroma"],("active link role color not painted",active_plain,active)
            # Same word must retain real ink and comparable measured extent;
            # active caret can add a few pixels, not erase the styled run.
            assert abs(active["box"][0]-fmt["box"][0])<=8 and abs(active["box"][1]-fmt["box"][1])<=8,(active,fmt)
            assert active["pixels"]>=fmt["pixels"]*.7,(active,fmt)
            if i==5:assert active["chroma"]>=fmt["chroma"]*.6,(active,fmt)
            results.append(dict(style=i,plain=plain,static=fmt,active_plain=active_plain,active=active))
            c("no_write",p,raw,st)
        screen(ui,run,"actual-rich-grid");c("mode",ui,"editor",raw);c("no_write",p,raw,st)
        return dict(grid=grid,pixels=results,labels=labs,theme=theme,actual_product_background_luma=theme_luma,exact=True)
def editing(binary,run,authored,visible,at,authored_at):
    raw,shown,start=fixture(authored);new=visible[:at]+"中"+visible[at:];next_authored=authored[:authored_at]+"中"+authored[authored_at:]
    want=expect(raw,"| "+authored+" | Peer |","| "+next_authored+" | Peer |")
    with c("host",binary,run,raw,shown)as(ui,p,st):
        focus(ui,start,visible);sel=select(ui,start,visible,at,at)
        evt(ui,type="type",text="中");t("cell",ui,start,1,0,new);clean(ui);c("no_write",p,raw,st);save(ui,p,want)
        screen(ui,run,"actual-inline-edit")
        undo_redo(ui,p,start,visible,new,raw,want,sel,[sel[0]+3]*2)
        return dict(directed_before=sel,exact_source=True,undo_redo=True)
def formatting(binary,run,style,command):
    value="Alpha 中文😀 Tail";marked={"bold":"**中文😀**","italic":"*中文😀*","strike":"~~中文😀~~","code":"`中文😀`"}[style]
    raw,shown,start=fixture(value);want=expect(raw,"中文😀",marked)
    with c("host",binary,run,raw,shown,size=(1320,900),duration=240) as(ui,p,st):
        focus(ui,start,value);sel=select(ui,start,value,9,6) # reverse 中文😀
        for disabled in ("format-heading-trigger","format-bullet","format-number","format-task","format-quote"):
            n=actual(ui,disabled);assert n.get("disabled"),n
        n=actual(ui,"format-"+style);assert not n.get("disabled"),n
        if command=="shortcut":key(ui,{"bold":"b","italic":"i"}[style],cmd=True)
        else:ui.tap("format-"+style)
        t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,want);screen(ui,run,"actual-toolbar-formatted")
        # Toggle same selection, then canonical Undo twice and Redo twice.
        ui.tap("format-"+style);t("cell",ui,start,1,0,value);save(ui,p,raw)
        for cmd,target in [(False,want),(False,raw),(True,want),(True,raw)]:
            key(ui,"z",cmd=True,shift=cmd);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,target)
        key(ui,"F6");assert c("until",lambda:any((n.get("key")or"").startswith("format-")and n.get("focused")for n in ui.tree()),"toolbar focus from cell")
        key(ui,"F6",shift=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);c("exact",p,raw)
        return dict(command=command,selection=sel,style_toggle_exact=True,canonical_undo_redo=True,dynamic_focus_return=True)
def caret_format(binary,run,empty):
    value="" if empty else "Alpha Word Tail";raw,shown,start=fixture(value)
    with c("host",binary,run,raw,shown)as(ui,p,st):
        focus(ui,start,value)
        if empty:
            # No-word safety: accept only a proven nonempty styled placeholder
            # (actual product contract) or explicit refusal with zero mutation.
            ui.tap("format-bold");n=t("cell",ui,start,1,0);actual_text=n["text"]
            if actual_text=="":
                c("no_write",p,raw,st);key(ui,"z",cmd=True);c("no_write",p,raw,st)
                screen(ui,run,"actual-empty-refusal")
                raise AssertionError("empty formatting remained unimplemented; safe refusal observed, not placeholder acceptance")
            # A concrete placeholder's actual visible text & selection must
            # exist; exact bytes are checked against known preexisting raw cell
            # trivia, not guessed from the renderer. Require source undo.
            assert actual_text.strip() and n["selection"]==[0,len(actual_text.encode())],n
            key(ui,"s",cmd=True);c("until",lambda:p.read_bytes()!=BOM+raw.encode(),"placeholder didn't save")
            got=p.read_bytes().decode("utf-8-sig")
            assert "**"+actual_text+"**" in got and got.replace("**"+actual_text+"**","",1)==raw,(got,raw)
            key(ui,"z",cmd=True);t("cell",ui,start,1,0,"");save(ui,p,raw)
            return dict(placeholder_supported=True,actual_text=actual_text)
        sel=select(ui,start,value,8,8);ui.tap("format-bold");t("cell",ui,start,1,0,value)
        want=expect(raw,"Word","**Word**");save(ui,p,want);screen(ui,run,"actual-caret-word-format")
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);save(ui,p,raw)
        return dict(caret_word_format=True,initial=sel)
def clipboard(binary,run):
    run.mkdir();sink=run/"Clipboard.md";sink.write_bytes(BOM+b"target:\r\n")
    seed=run/"Seed.md";seed.write_bytes(BOM+b"KEEP")
    whole_sink=run/"WholeClipboard.md";whole_sink.write_bytes(BOM+b"target:\r\n")
    authored='**甲中文乙** [Label](https://example.invalid "title")';value="甲中文乙 Label"
    raw,shown,start=fixture(authored)
    with c("host",binary,run/"native",raw,shown,extra=[sink,seed,whole_sink],duration=300)as(ui,p,st):
        focus(ui,start,value);sel=select(ui,start,value,3,1);key(ui,"c",cmd=True);t("selected",ui,start,1,0,sel);c("no_write",p,raw,st)
        copied=c("clipboard_sink",ui,sink,"中文")
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live",shown);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel)
        key(ui,"x",cmd=True);after="甲乙 Label";want=expect(raw,"甲中文乙","甲乙");t("cell",ui,start,1,0,after);save(ui,p,want)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,raw)
        key(ui,"v",cmd=True);t("cell",ui,start,1,0,value);save(ui,p,raw)
        c("seed",ui,seed);c("tap_tab",ui,"Actual.md");c("mode",ui,"live",shown);focus(ui,start,value)
        # W3b2c explicitly authorizes complete selected direct runs. The
        # former whole-cell refusal now has a strict positive contract: all
        # visible text and both proved marker pairs are removed, clipboard
        # gets only the original visible selection, single canonical Undo/Redo.
        whole=select(ui,start,value,len(value),0)
        empty=expect(raw,authored,"")
        key(ui,"x",cmd=True);t("cell",ui,start,1,0,"");t("selected",ui,start,1,0,[0,0]);save(ui,p,empty)
        complete_copy=c("clipboard_sink",ui,whole_sink,value)
        assert complete_copy=="target:"+value+EOL
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live",shown);t("cell",ui,start,1,0,"")
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,whole);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"");save(ui,p,empty)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,whole);save(ui,p,raw)
        # Preserve genuine protected-crossing refusal: only tails/heads of
        # the bold and link are selected, no whole marker pair is authorized.
        c("seed",ui,seed);c("tap_tab",ui,"Actual.md");c("mode",ui,"live",shown);focus(ui,start,value)
        cross=select(ui,start,value,6,2);fresh=c("stamp",p)
        key(ui,"x",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,cross);c("no_write",p,raw,fresh)
        c("consume_seed",ui,seed);c("exact",seed,"KEEP")
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live",shown);focus(ui,start,value)
        sel=select(ui,start,value,3,1);evt(ui,type="paste",text="unsafe|pipe"+EOL+"line")
        actual(ui,"live-pending-cell");c("no_write",p,raw,fresh);screen(ui,run,"actual-paste-refusal")
        ui.tap("live-cell-discard");t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);clean(ui);c("no_write",p,raw,fresh)
        return dict(visible_clipboard=copied,exact_partial_style_cut=True,whole_rich_cell_cut_and_undo_redo=True,whole_visible_only_clipboard=complete_copy,protected_cut_clipboard_preserved=True,unsafe_paste_recovery_discard=True)
def ime(binary,run,external=None):
    authored="**前缀中文**";value="前缀中文";raw,shown,start=fixture(authored);newer=expect(raw,"前缀中文","新版磁盘")
    with c("host",binary,run,raw,shown,watching=bool(external),autosave=bool(external),duration=240)as(ui,p,st):
        focus(ui,start,value);sel=select(ui,start,value,4,2)
        evt(ui,type="ime",preedit="候",cursor=[3,3]);t("cell",ui,start,1,0,"前缀候")
        c("no_write",p,raw,st);screen(ui,run,"actual-selected-suffix-preedit")
        if external:
            fresh=c("atomic_replace",p,newer);actual(ui,"external-conflict");c("no_write",p,newer,fresh)
            if external=="cancel":
                evt(ui,type="ime",preedit="");t("cell_label_contains",ui,start,1,0,"新版磁盘")
                c("until",lambda:not node(ui,"external-conflict"),"cancel didn't adopt newer disk");c("no_write",p,newer,fresh)
            else:
                evt(ui,type="ime",commit="候");t("cell",ui,start,1,0,"前缀候");actual(ui,"external-conflict")
                c("until",lambda:c("detached_code_draft",run,expect(raw,"前缀中文","前缀候")),"canonical detached recovery missing")
                key(ui,"s",cmd=True);c("no_write",p,newer,fresh)
            return dict(phase=external,external_never_overwritten=True)
        # Preedit must never dispatch style commands or explicit Save.
        for ch in ("b","i","s","c","x","v"):
            key(ui,ch,cmd=True);t("cell",ui,start,1,0,"前缀候");c("no_write",p,raw,st)
        evt(ui,type="ime",preedit="");t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);c("no_write",p,raw,st)
        evt(ui,type="ime",preedit="候",cursor=[3,3]);evt(ui,type="ime",commit="候")
        t("cell",ui,start,1,0,"前缀候");want=expect(raw,"前缀中文","前缀候");save(ui,p,want)
        undo_redo(ui,p,start,value,"前缀候",raw,want,sel,[9,9])
        return dict(actual_suffix_preedit_cancel_commit=True,original_prefix_preserved=True,undo_redo=True)
def fallback(binary,run,syntax):
    raw,_shown,_=fixture(syntax)
    with c("host",binary,run,raw,raw,allow_raw=True)as(ui,p,st):
        actual(ui,"live-source-hint");assert not any((n.get("key")or"").startswith("live-table-cell-")for n in ui.tree())
        c("display",ui,raw);c("no_write",p,raw,st);screen(ui,run,"actual-explicit-raw-fallback");c("mode",ui,"editor",raw);c("exact",p,raw)
        return dict(explicit_raw=True,exact=True)
def move(binary,run):
    table=raw_table([("**中文**","`Code`"),("*italic*","[Label](https://example.invalid)")]);raw,shown,start=t("fixture",table)
    want,_,_=t("fixture",raw_table([("*italic*","[Label](https://example.invalid)"),("**中文**","`Code`")]))
    with c("host",binary,run,raw,shown,duration=240) as(ui,p,st):
        focus(ui,start,"中文");sel=select(ui,start,"中文",2,0)
        s("open_menu",ui,"footer",start,1,0);s("choose",ui,"move-row-down")
        t("cell",ui,start,2,0,"中文");save(ui,p,want);screen(ui,run,"actual-rich-row-move")
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"中文");t("selected",ui,start,1,0,sel);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,2,0,"中文");save(ui,p,want)
        return dict(exact_move=True,undo_redo=True)
def wrap(binary,run):
    value="中文测试文字ABC"*28;authored="**"+value+"**";table=raw_table([(authored,"短行","尾"),("Short","短行","尾")],headers=("A","B","C"))
    raw,shown,start=t("fixture",table)
    with c("host",binary,run,raw,shown,size=(584,1100),scale=1.5,theme="dark",duration=300)as(ui,p,st):
        theme_luma=actual_theme(ui,run,"dark",shown)
        g=t("grid",ui,start,3,3);assert g["cells"][1][0][3]>2*g["cells"][2][0][3],g
        # Real native wrap proof and caret on a second visual line via keyboard.
        focus(ui,start,value);first=select(ui,start,value,0,0);a=t("cell",ui,start,1,0,value)["caret"]
        for pos in range(1,len(value)+1):
            key(ui,"Right")
            boundary=len(value[:pos].encode());sel=[boundary,boundary]
            t("selected",ui,start,1,0,sel)
            b=t("cell",ui,start,1,0,value)["caret"]
            if b[1]+.02>=a[1]+a[3] and b[1]>a[1]:break
        else:raise AssertionError("navigation never reached the next visual row")
        # Adjacent real visual row carets are allowed to share exactly one
        # boundary; require distinct downward placement and no meaningful
        # interval overlap (0.02pt covers inspector rounding only).
        assert b[1]>a[1] and b[1]+.02>=a[1]+a[3],(a,b)
        screen(ui,run,"actual-second-visual-line-caret")
        evt(ui,type="type",text="Q");new=value[:pos]+"Q"+value[pos:];t("cell",ui,start,1,0,new)
        want=expect(raw,authored,"**"+new+"**");save(ui,p,want);screen(ui,run,"actual-long-three-column-wrap")
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,new);save(ui,p,want)
        return dict(grid=g,observed_wrap_scalar_offset=pos,actual_carets=[a,b],actual_product_background_luma=theme_luma,exact_wrap_edit_and_undo_redo=True)

def actual_anchor(binary,run,phase):
    raw,shown,start=fixture("中文","中文");first="改🙂x";partial="改中文"
    original="| 中文 | 中文 |";new=expect(raw,original,"| "+first+" | 中文 |");part=expect(raw,original,"| "+partial+" | 中文 |")
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        focus(ui,start,"中文");select(ui,start,"中文",2,0)
        evt(ui,type="paste",text=first);t("cell",ui,start,1,0,first);save(ui,p,new)
        if phase=="focus":
            focus(ui,start,"中文",col=1);focus(ui,start,first)
        direction=select(ui,start,first,1,3) if phase=="paste" else select(ui,start,first,3,1)
        if phase=="ime":
            before=c("stamp",p)
            evt(ui,type="ime",preedit="候",cursor=[3,3]);t("cell",ui,start,1,0,"改候");c("no_write",p,new,before)
            evt(ui,type="ime",preedit="");t("cell",ui,start,1,0,first);t("selected",ui,start,1,0,direction);c("no_write",p,new,before)
            evt(ui,type="ime",preedit="候",cursor=[3,3]);evt(ui,type="ime",commit="中文")
        else:evt(ui,type="paste",text="中文")
        t("cell",ui,start,1,0,partial);clean(ui);save(ui,p,part)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,first);t("selected",ui,start,1,0,direction);save(ui,p,new)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,partial);save(ui,p,part)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,first);save(ui,p,new)
        whole=select(ui,start,first,3,0)
        evt(ui,type="paste",text="中文");t("cell",ui,start,1,0,"中文");save(ui,p,raw)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,first);t("selected",ui,start,1,0,whole);save(ui,p,new)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"中文");save(ui,p,raw)
        c("mode",ui,"editor",raw);c("exact",p,raw)
        return dict(actual_suffix_edit_keeps_prefix=True,phase=phase,exact_source_roundtrip=True,undo_redo=True)
def nested_selection(binary,run,reverse):
    authored="**前 _中文_ 后**";value="前 中文 后";new="前 改字 后"
    raw,shown,start=fixture(authored);want=expect(raw,authored,"**前 _改字_ 后**")
    with c("host",binary,run,raw,shown,duration=240)as(ui,p,st):
        focus(ui,start,value);sel=select(ui,start,value,4,2)if reverse else select(ui,start,value,2,4)
        evt(ui,type="paste",text="改字");t("cell",ui,start,1,0,new);clean(ui);save(ui,p,want)
        after=[len("前 改字".encode())]*2
        undo_redo(ui,p,start,value,new,raw,want,sel,after)
        return dict(nested_source_exact=True,reverse=reverse,undo_redo=True)
def raw_selection(binary,run):
    raw,shown,start=fixture("**word**")
    with c("host",binary,run,raw,shown,duration=240)as(ui,p,st):
        c("mode",ui,"editor",raw);at=c("offset",ui,"**word**",1);c("pointer",ui,at);c("selected",ui,[at,at])
        c("mode",ui,"live",shown);n=t("cell",ui,start,1,0,"**word**")
        assert n.get("focused");actual(ui,"live-table-hint");screen(ui,run,"actual-raw-marker-selection")
        evt(ui,type="type",text="Q");t("cell",ui,start,1,0,"**word**");c("no_write",p,raw,st)
        c("mode",ui,"editor",raw);c("selected",ui,[at,at]);c("exact",p,raw)
        return dict(read_only_hidden_raw=True,source_selection_exact=True)
def code_three_column_flow(binary,run):
    table=raw_table([("`inspect`","中文项目参数","读取用户选择的当前值"),
        ("`compare`","多行中文说明与英文 Alpha 文本，继续检查每个字段是否完整，再验证原始格式和内容","逐项显示差异，保留来源"),
        ("`export`","普通文本输入","写出明确目标")],headers=("Command","Input","Result"))
    raw,shown,start=t("fixture",table)
    with c("host",binary,run,raw,shown,size=(1120,860),scale=1.5,duration=300)as(ui,p,st):
        c("mode",ui,"preview");c("until",lambda:any(n.get("role")=="table"for n in ui.tree()),"actual Preview table absent")
        screen(ui,run,"actual-three-column-preview");c("mode",ui,"live",shown)
        wide=t("grid",ui,start,4,3)
        ack=ui.rpc("window.resize",{"width":620,"height":720,"awaitFrame":True},timeout=25);assert ack.get("presented");ui.size=(620,720);c("idle",ui)
        narrow=t("grid",ui,start,4,3);assert narrow["table"][2]<wide["table"][2]and narrow["table"][3]>wide["table"][3],(wide,narrow)
        focus(ui,start,"inspect");sel=select(ui,start,"inspect",3,3)
        evt(ui,type="type",text="Q");t("cell",ui,start,1,0,"insQpect");want=expect(raw,"`inspect`","`insQpect`")
        save(ui,p,want);key(ui,"z",cmd=True);t("cell",ui,start,1,0,"inspect");save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"insQpect");save(ui,p,want)
        key(ui,"Tab");t("cell",ui,start,1,1,"中文项目参数");screen(ui,run,"actual-three-column-narrow-live")
        c("mode",ui,"editor",want);c("mode",ui,"split",want);c("mode",ui,"preview");c("mode",ui,"live",shown)
        t("cell",ui,start,1,1,"中文项目参数");c("exact",p,want)
        return dict(actual_preview_live=True,wide_geometry=wide,narrow_geometry=narrow,source_exact=True,mode_roundtrip=True)
def caret_existing_style(binary,run):
    raw,shown,start=fixture("**Alpha Word Tail**");value="Alpha Word Tail";want=expect(raw,"**Alpha Word Tail**",value)
    with c("host",binary,run,raw,shown,duration=240)as(ui,p,st):
        focus(ui,start,value);sel=select(ui,start,value,8,8)
        ui.tap("format-bold");t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,want)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,sel);save(ui,p,want)
        return dict(whole_certified_run_toggle=True,collapsed_caret_preserved=True,undo_redo=True)

def startup_records(run,expected):
    records=[]
    for log in run.rglob("nomder-app.log*"):
        for line in log.read_text().splitlines():
            try:r=json.loads(line)
            except ValueError:continue
            if r.get("target")=="app" and r.get("event")=="startup":
                records.append(dict(file=str(log.relative_to(run)),version=r.get("fields",{}).get("build_version")))
    assert records and all(r["version"] for r in records),("missing actual startup identity",run,records)
    if expected is not None:assert all(r["version"]==expected for r in records),(expected,records)
    return records

def main():
    ap=argparse.ArgumentParser();ap.add_argument("binary",type=Path);ap.add_argument("output",type=Path);ap.add_argument("--helper-dir",type=Path,default=Path(__file__).parent);ap.add_argument("--expected-version");ap.add_argument("--baseline",action="store_true");ap.add_argument("--case",action="append");a=ap.parse_args();out=a.output.resolve();out.mkdir(parents=True,exist_ok=False);bind(a.helper_dir)
    cases={"baseline-rich-fallback":baseline} if a.baseline else {
      "R01-light-pixels":lambda b,r:styles(b,r,"light"),"R02-dark-pixels":lambda b,r:styles(b,r,"dark"),
      **{"R03-"+name:lambda b,r,x=x:editing(b,r,*x) for name,x in {
      "bold":("**中文😀**","中文😀",1,3),"italic":("*Alpha*","Alpha",2,3),"strike":("~~gone~~","gone",2,4),"code":("`code`","code",2,3),
      "link":('[Label](https://example.invalid "title")',"Label",2,3),"nested":("***中文😀***","中文😀",2,5)}.items()},
      **{"R04-"+name:lambda b,r,name=name:formatting(b,r,name,"shortcut" if name in ("bold","italic")else"toolbar") for name in ("bold","italic","strike","code")},
      "R05-caret-word":lambda b,r:caret_format(b,r,False),"R05-empty":lambda b,r:caret_format(b,r,True),
      "R06-clipboard":clipboard,"R07-ime":ime,"R07-external-cancel":lambda b,r:ime(b,r,"cancel"),"R07-external-commit":lambda b,r:ime(b,r,"commit"),
      **{"R08-"+name:lambda b,r,x=x:fallback(b,r,x)for name,x in {"entity":"A &amp; B","padded-code":"` x `","image":"![Alt](sample.png)","html":"<i>x</i>","autolink":"<https://example.invalid>"}.items()},
      "R08-pipe":lambda b,r:t("native_pipe",b,r,surrounded=True),"R09-rich-row-move":move,"R10-three-column-wrap":wrap,"R11-code-three-column-flow":code_three_column_flow,
      "R12-raw-marker-selection":raw_selection,"R13-nested-forward":lambda b,r:nested_selection(b,r,False),"R13-nested-reverse":lambda b,r:nested_selection(b,r,True),
      "R14-existing-style-caret":caret_existing_style,**{f"R15-anchor-{phase}":lambda b,r,phase=phase:actual_anchor(b,r,phase)for phase in ("paste","ime","focus")}}
    all_names=set(cases)
    if a.case:cases={k:cases[k]for k in a.case}
    res=dict(binary_sha256=hashlib.sha256(a.binary.read_bytes()).hexdigest(),baseline=a.baseline,cases={},failures={},selected=list(cases))
    for name,fn in cases.items():
        try:
            result=fn(a.binary.resolve(),out/name)
            result["actual_startup"]=startup_records(out/name,a.expected_version)
            res["cases"][name]=result
        except Exception as exc:res["failures"][name]={"error":repr(exc),"traceback":traceback.format_exc()};print("FAIL",name,repr(exc),flush=True)
        else:print(name,"BASELINE_RED_CONFIRMED" if a.baseline else "PASS",flush=True)
        (out/"partial.json").write_text(json.dumps(res,ensure_ascii=False,indent=2)+"\n")
    ok=not res["failures"] and len(res["cases"])==len(cases)
    res["complete_acceptance"]=ok and set(cases)==all_names and not a.baseline;res["baseline_complete"]=ok and set(cases)==all_names and a.baseline
    (out/"result.json").write_text(json.dumps(res,ensure_ascii=False,indent=2)+"\n");raise SystemExit(0 if ok else 1)
if __name__=="__main__":main()
