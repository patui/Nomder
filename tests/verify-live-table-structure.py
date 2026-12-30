#!/usr/bin/env python3
"""Native W3b2a table-local structure replay, synthetic documents only.

Expected source strings are authored here, not derived from the product
planner. Real native event input (not state injection), exact file bytes,
directed selection, visible grid/highlight geometry and Undo/Redo.
"""
import argparse,hashlib,json,runpy,time,traceback
from pathlib import Path

H={};T={};EOL="\r\n";BOM=b"\xef\xbb\xbf"
HEAD="| A | B |"+EOL
DELIM="| :--- | ---: |"+EOL
ROW1="| Same | 中文 |"+EOL
ROW2="| Same | Tail |"+EOL
EMPTY="| | |"+EOL
TABLE=HEAD+DELIM+ROW1+ROW2

def c(n,*a,**kw):return H[n](*a,**kw)
def t(n,*a,**kw):return T[n](*a,**kw)
def node(ui,k):return c("node",ui,k)
def actual(ui,k):return c("actual_node",ui,k)
def until(fn,msg,seconds=12):return c("until",fn,msg,seconds=seconds)
def key(ui,k,**mods):return c("key",ui,k,**mods)
def event(ui,**kw):return c("event",ui,**kw)
def screen(ui,run,name):return c("screenshot",ui,run/(name+".png"))
def menu_node(ui):return node(ui,"live-table-menu-menu")
def menu(ui):return actual(ui,"live-table-menu-menu")
def dialog_node(ui):
    return next((n for n in ui.tree() if (n.get("key") or "").startswith("live-table-delete-dialog") and n.get("role")=="dialog" and n.get("opacity",1)>.5),None)
def dialog(ui):return until(lambda:dialog_node(ui),"actual table-delete dialog missing")
def closed(ui):
    until(lambda:not menu_node(ui) and not dialog_node(ui),"native table popup did not close")
def click_center(ui,n):
    x,y,w,h=n["rect"];event(ui,type="tap",x=x+w/2,y=y+h/2)
def right_cell(ui,start,row,col):
    n=actual(ui,t("ck",start,row,col));x,y,w,h=n["rect"]
    event(ui,type="tap",button="secondary",x=x+w/2,y=y+h/2)
    return (x+w/2,y+h/2)
def open_menu(ui,route,start,row,col):
    if route=="footer":click_center(ui,actual(ui,"live-table-actions"))
    elif route=="keyboard":key(ui,"F10",shift=True)
    else:right_cell(ui,start,row,col)
    m=menu(ui);assert m.get("role")=="menu",m
    label=m.get("label") or m.get("text") or ""
    assert f"Column {col+1}" in label,("wrong table context",label,row,col)
    assert ("Header row" if row==0 else f"Row {row+1}") in label,("wrong table row context",label,row,col)
    return m
def menu_item(ui,name):
    ident="live-table-"+name
    for _ in range(15):
        m=menu(ui);x,y,w,h=m["rect"];n=node(ui,ident)
        if n:
            a,b,v,z=n["rect"]
            if x<a+v/2<x+w and y+2<b+z/2<y+h-2:return n
            dy=450 if b+z/2<y else -450
        else:dy=-400
        event(ui,type="wheel",x=x+w/2,y=y+h*.6,dy=dy,precise=True);c("idle",ui)
    raise AssertionError(("menu item not actually reachable",ident))
def choose(ui,name,confirmation=False):
    n=menu_item(ui,name);assert not n.get("disabled"),("unexpectedly disabled command",n)
    click_center(ui,n)
    if confirmation:
        dialog(ui)
        until(lambda:(node(ui,"live-table-delete-cancel") or {}).get("focused"),"Cancel is not default focused")
        click_center(ui,actual(ui,"live-table-delete-confirm"))
    closed(ui)
def cell_value(ui,start,row,col,value,sel=None):
    n=t("cell",ui,start,row,col,value)
    if sel is not None:t("selected",ui,start,row,col,sel)
    return n
def direct_select(ui,start,row,col,value):
    if value:return t("select_all",ui,start,row,col,value,True)
    return [0,0]
def verify_change(binary,run,spec):
    before=spec.get("table",TABLE);after=spec["after"];shape=spec["shape"];next_shape=spec["next_shape"]
    raw,shown,start=t("fixture",before);want,after_shown,_=t("fixture",after)
    row,col,value=spec["target"];nr,nc,new_value=spec["dest"]
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        original=t("grid",ui,start,*shape)
        t("activate",ui,start,row,col,value);sel=direct_select(ui,start,row,col,value)
        m=open_menu(ui,spec.get("route","footer"),start,row,col)
        c("no_write",p,raw,st)
        screen(ui,run,"actual-local-table-context")
        choose(ui,spec["action"],spec.get("confirm",False))
        cell_value(ui,start,nr,nc,new_value,[0,0])
        changed=t("grid",ui,start,*next_shape)
        c("display",ui,after_shown);c("no_write",p,raw,st);c("save",ui,p,want)
        screen(ui,run,"actual-structural-result")
        # A real single Undo restores the exact prior directed cell selection
        # and physical structure, not just equal-looking text.
        key(ui,"z",cmd=True);cell_value(ui,start,row,col,value,sel)
        t("grid",ui,start,*shape);c("display",ui,shown);c("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell_value(ui,start,nr,nc,new_value,[0,0])
        t("grid",ui,start,*next_shape);c("save",ui,p,want)
        c("mode",ui,"editor",want);c("exact",p,want)
        return dict(menu_label=m.get("label"),prior=sel,target=[row,col],destination=[nr,nc],
                    original=original,changed=changed,exact_one_undo_redo=True,
                    exact_source_escape=True,action=spec["action"])

def specs():
    swapped_rows=HEAD+DELIM+ROW2+ROW1
    swapped_cols="| B | A |"+EOL+"| ---: | :--- |"+EOL+"| 中文 | Same |"+EOL+"| Tail | Same |"+EOL
    return {
        "S01-append-row":dict(action="append-row",target=(1,1,"中文"),dest=(3,0,""),after=TABLE+EMPTY,shape=(3,2),next_shape=(4,2)),
        "S02-insert-row-above":dict(action="row-above",target=(2,1,"Tail"),dest=(2,0,""),after=HEAD+DELIM+ROW1+EMPTY+ROW2,shape=(3,2),next_shape=(4,2),route="keyboard"),
        "S03-insert-row-below-header":dict(action="row-below",target=(0,0,"A"),dest=(1,0,""),after=HEAD+DELIM+EMPTY+ROW1+ROW2,shape=(3,2),next_shape=(4,2)),
        "S04-delete-row-confirm":dict(action="delete-row",target=(1,1,"中文"),dest=(1,0,"Same"),after=HEAD+DELIM+ROW2,shape=(3,2),next_shape=(2,2),confirm=True),
        "S05-move-row-up":dict(action="move-row-up",target=(2,1,"Tail"),dest=(1,1,"Tail"),after=swapped_rows,shape=(3,2),next_shape=(3,2),route="keyboard"),
        "S06-move-row-down":dict(action="move-row-down",target=(1,1,"中文"),dest=(2,1,"中文"),after=swapped_rows,shape=(3,2),next_shape=(3,2)),
        "S07-insert-column-left":dict(action="column-left",target=(1,1,"中文"),dest=(1,1,""),after="| A | | B |"+EOL+"| :--- | --- | ---: |"+EOL+"| Same | | 中文 |"+EOL+"| Same | | Tail |"+EOL,shape=(3,2),next_shape=(3,3)),
        "S08-insert-column-right":dict(action="column-right",target=(0,1,"B"),dest=(0,2,""),after="| A | B | |"+EOL+"| :--- | ---: | --- |"+EOL+"| Same | 中文 | |"+EOL+"| Same | Tail | |"+EOL,shape=(3,2),next_shape=(3,3)),
        "S09-delete-column-left":dict(action="delete-column",target=(2,0,"Same"),dest=(2,0,"Tail"),after="| B |"+EOL+"| ---: |"+EOL+"| 中文 |"+EOL+"| Tail |"+EOL,shape=(3,2),next_shape=(3,1),confirm=True),
        "S10-delete-column-right":dict(action="delete-column",target=(0,1,"B"),dest=(0,0,"A"),after="| A |"+EOL+"| :--- |"+EOL+"| Same |"+EOL+"| Same |"+EOL,shape=(3,2),next_shape=(3,1),confirm=True),
        "S11-move-column-left":dict(action="move-column-left",target=(1,1,"中文"),dest=(1,0,"中文"),after=swapped_cols,shape=(3,2),next_shape=(3,2)),
        "S12-move-column-right":dict(action="move-column-right",target=(2,0,"Same"),dest=(2,1,"Same"),after=swapped_cols,shape=(3,2),next_shape=(3,2)),
        "S13-align-default":dict(action="align-default",target=(1,0,"Same"),dest=(1,0,"Same"),after=TABLE.replace(":--- ","--- ",1),shape=(3,2),next_shape=(3,2)),
        "S14-align-left":dict(action="align-left",target=(1,1,"中文"),dest=(1,1,"中文"),after=TABLE.replace("---: ",":--- ",1),shape=(3,2),next_shape=(3,2)),
        "S15-align-center":dict(action="align-center",target=(0,0,"A"),dest=(0,0,"A"),after=TABLE.replace(":--- ",":---: ",1),shape=(3,2),next_shape=(3,2)),
        "S16-align-right":dict(action="align-right",target=(2,0,"Same"),dest=(2,0,"Same"),after=TABLE.replace(":--- ","---: ",1),shape=(3,2),next_shape=(3,2)),
        "S17-delete-mixed-final-eol":dict(action="delete-row",target=(2,1,"Tail"),dest=(1,0,"Same"),table=HEAD+DELIM.replace(EOL,"\n")+ROW1.replace(EOL,"\n")+ROW2,after=HEAD+DELIM.replace(EOL,"\n")+ROW1.replace(EOL,"\n"),shape=(3,2),next_shape=(2,2),confirm=True),
    }

def eof_navigation(binary,run):
    raw="| A |\r\n| --- |";shown="";start=0
    added="| A |\r\n| --- |\r\n| |"
    typed="| A |\r\n| --- |\r\n| 中|"
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        t("grid",ui,start,1,1);t("activate",ui,start,0,0,"A")
        open_menu(ui,"footer",start,0,0);choose(ui,"append-row")
        cell_value(ui,start,1,0,"",[0,0]);t("grid",ui,start,2,1)
        c("no_write",p,raw,st);c("save",ui,p,added)
        event(ui,type="type",text="中");cell_value(ui,start,1,0,"中")
        c("save",ui,p,typed)
        key(ui,"z",cmd=True);cell_value(ui,start,1,0,"",[0,0]);c("save",ui,p,added)
        key(ui,"z",cmd=True);cell_value(ui,start,0,0,"A");t("grid",ui,start,1,1);c("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell_value(ui,start,1,0,"",[0,0])
        key(ui,"Tab",shift=True);cell_value(ui,start,0,0,"A")
        key(ui,"Enter");cell_value(ui,start,1,0,"")
        # Explicit deletion of an empty body row restores nonterminated EOF.
        open_menu(ui,"footer",start,1,0);choose(ui,"delete-row")
        cell_value(ui,start,0,0,"A",[0,0]);c("save",ui,p,raw)
        c("mode",ui,"editor",raw);c("exact",p,raw)
        return dict(header_only_actual=True,append_type_two_separate_undo=True,back_tab_enter_new_structure=True,explicit_delete_empty_and_exact_eof=True)

def inactive_context(binary,run):
    block=TABLE
    raw="Before"+EOL*2+block+EOL+block+EOL+"After"+EOL
    shown="Before"+EOL*6+"After"+EOL
    start=len(("Before"+EOL*2).encode());second=start+len((block+EOL).encode())
    after="Before"+EOL*2+block+EOL+HEAD+DELIM+ROW2+ROW1+EOL+"After"+EOL
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        g1=t("grid",ui,start,3,2);g2=t("grid",ui,second,3,2)
        t("activate",ui,start,1,1,"中文");sel=direct_select(ui,start,1,1,"中文")
        for _ in range(2):
            open_menu(ui,"right",second,2,1)
            a=actual(ui,t("ik",start,1,1));assert a.get("text")=="中文"
            assert not node(ui,t("ik",second,2,1))
            c("no_write",p,raw,st)
            if _==0:
                screen(ui,run,"actual-inactive-duplicate-context")
                key(ui,"Escape");closed(ui);cell_value(ui,start,1,1,"中文",sel)
        choose(ui,"move-row-up");cell_value(ui,second,1,1,"Tail",[0,0])
        t("grid",ui,start,3,2);t("grid",ui,second,3,2)
        c("no_write",p,raw,st);c("save",ui,p,after)
        key(ui,"z",cmd=True);cell_value(ui,start,1,1,"中文",sel);c("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell_value(ui,second,1,1,"Tail",[0,0]);c("save",ui,p,after)
        c("mode",ui,"editor",after);c("exact",p,after)
        return dict(first=g1,second=g2,original_reverse_selector=sel,escape_preserved_active_owner=True,
                    exact_second_table_action=True,undo_restored_original_other_table_cell=True)

def disabled_and_cancel(binary,run):
    table="| A |"+EOL+"| --- |"+EOL+"| 中文 |"+EOL
    raw,shown,start=t("fixture",table)
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        t("activate",ui,start,0,0,"A");sel=direct_select(ui,start,0,0,"A")
        open_menu(ui,"keyboard",start,0,0)
        disabled=[]
        for n in ("delete-row","move-row-up","move-row-down","row-above","move-column-left","move-column-right","delete-column","align-default"):
            item=menu_item(ui,n);assert item.get("disabled"),("unsupported command exposed",n,item);disabled.append(n)
        click_center(ui,menu_item(ui,"delete-column"));assert menu_node(ui);c("no_write",p,raw,st)
        key(ui,"Escape");closed(ui);cell_value(ui,start,0,0,"A",sel)
        t("activate",ui,start,1,0,"中文");sel=direct_select(ui,start,1,0,"中文")
        open_menu(ui,"footer",start,1,0);click_center(ui,menu_item(ui,"delete-row"))
        dialog(ui)
        until(lambda:(node(ui,"live-table-delete-cancel") or {}).get("focused"),"Cancel not focused")
        screen(ui,run,"actual-nonempty-delete-confirmation")
        key(ui,"Escape");closed(ui);cell_value(ui,start,1,0,"中文",sel)
        c("no_write",p,raw,st);c("history_empty",ui,run);c("mode",ui,"editor",raw);c("exact",p,raw)
        return dict(disabled=disabled,disabled_click_did_not_mutate=True,delete_cancel_selection=sel,no_history=True)

def stale_external(binary,run):
    raw,shown,start=t("fixture",TABLE)
    replacement=raw.replace("中文","文字",1)
    with c("host",binary,run,raw,shown,watching=True,duration=300)as(ui,p,st):
        t("activate",ui,start,1,1,"中文");open_menu(ui,"footer",start,1,1)
        click_center(ui,menu_item(ui,"delete-column"));dialog(ui)
        fresh=c("atomic_replace",p,replacement)
        until(lambda:not dialog_node(ui),"stale table deletion dialog remained after external replacement")
        t("cell_label_contains",ui,start,1,1,"文字");c("no_write",p,replacement,fresh)
        c("mode",ui,"editor",replacement);c("exact",p,replacement)
        screen(ui,run,"actual-external-change-no-stale-confirm")
        return dict(external_change_retired_confirmation=True,new_exact_disk_not_overwritten=True)

def input_guards(binary,run):
    raw,shown,start=t("fixture",TABLE)
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        t("activate",ui,start,1,1,"中文");key(ui,"Home",cmd=True);key(ui,"Right")
        event(ui,type="ime",preedit="候",cursor=[3,3]);cell_value(ui,start,1,1,"中候文")
        key(ui,"F10",shift=True);c("idle",ui);assert not menu_node(ui)
        c("no_write",p,raw,st)
        # Explicit cancel and refusal, then confirm the previously guarded
        # owner and its source were not changed.
        event(ui,type="ime",preedit="");cell_value(ui,start,1,1,"中文",[3,3]);c("no_write",p,raw,st)
        direct_select(ui,start,1,1,"中文");event(ui,type="paste",text="bad|separator"+EOL+"line")
        actual(ui,"live-pending-cell");right_cell(ui,start,2,0);c("idle",ui)
        assert not menu_node(ui);actual(ui,"live-pending-cell");c("no_write",p,raw,st)
        screen(ui,run,"actual-blocked-structure-pending-input")
        ui.tap("live-cell-discard");until(lambda:not node(ui,"live-pending-cell"),"discard did not settle")
        t("activate",ui,start,1,1,"中文")
        open_menu(ui,"footer",start,1,1);choose(ui,"row-below")
        cell_value(ui,start,2,0,"",[0,0]);wanted=raw.replace(ROW1+ROW2,ROW1+EMPTY+ROW2)
        c("save",ui,p,wanted);key(ui,"z",cmd=True);c("save",ui,p,raw)
        return dict(real_ime_block=True,pending_attempt_guard=True,explicit_structure_after_discard_and_undo=True)

def settings_click(ui,mode,show):
    target=f"settings-view-mode-{mode}-"+("show" if show else "hide")
    x,y,w,h=actual(ui,"settings-content")["rect"]
    for _ in range(15):
        n=node(ui,target)
        if n:
            a,b,v,z=n["rect"]
            if x<a+v/2<x+w and y+2<b+z/2<y+h-2:
                click_center(ui,n);c("idle",ui);return
            delta=500 if b+z/2<y else -500
        else:delta=-400
        event(ui,type="wheel",x=x+w*.6,y=y+h*.65,dy=delta,precise=True);c("idle",ui)
    raise AssertionError("Settings mode control unreachable")

def hidden_source(binary,run):
    raw,shown,start=t("fixture",TABLE)
    want,after_shown,_=t("fixture",HEAD+DELIM+ROW1+EMPTY+ROW2)
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        ui.tap("more");ui.tap("settings");actual(ui,"settings-content");settings_click(ui,"source",False)
        pref=run/"host/state/view-modes-v1";expected=b"nomder-view-modes-v1 source=0 live=1 split=1 preview=1\n"
        until(lambda:pref.is_file() and pref.read_bytes()==expected,"Source preference not persisted")
        ui.tap("settings-back");until(lambda:not node(ui,"settings-back") and not node(ui,"mode-editor"),"ordinary Source entry not hidden")
        t("activate",ui,start,1,1,"中文")
        open_menu(ui,"footer",start,1,1);choose(ui,"row-below")
        cell_value(ui,start,2,0,"",[0,0]);c("no_write",p,raw,st)
        ui.tap("live-table-source-open");c("display",ui,want)
        time.sleep(1.5);c("idle",ui);c("display",ui,want);assert node(ui,"mode-editor")
        ui.tap("input");key(ui,"z",cmd=True);c("display",ui,raw);c("no_write",p,raw,st)
        key(ui,"z",cmd=True,shift=True);c("display",ui,want);c("save",ui,p,want)
        screen(ui,run,"actual-hidden-source-escape-after-structure")
        c("mode",ui,"live",after_shown);until(lambda:not node(ui,"mode-editor"),"ordinary Source preference not restored")
        t("grid",ui,start,4,2);assert pref.read_bytes()==expected;c("exact",p,want)
        return dict(actual_structural_action_before_escape=True,exact_hidden_source_undo_redo=True,preference_unchanged=True)

def no_active_context(binary,run):
    raw,shown,start=t("fixture",TABLE)
    want,after_shown,_=t("fixture",HEAD+DELIM+ROW1+EMPTY+ROW2)
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        x,y,w,h=c("field",ui)["rect"];event(ui,type="tap",x=x+6,y=y+10)
        key(ui,"Home",cmd=True);key(ui,"Right");key(ui,"Right")
        key(ui,"Right",shift=True);key(ui,"Right",shift=True)
        c("selected",ui,[2,4])
        open_menu(ui,"right",start,1,1)
        assert not any((n.get("key") or "").startswith(f"live-table-cell-{start}-") and (n.get("key") or "").endswith("-input") and n.get("opacity",1)>.5 for n in ui.tree())
        c("no_write",p,raw,st)
        choose(ui,"row-below");cell_value(ui,start,2,0,"",[0,0]);c("save",ui,p,want)
        key(ui,"z",cmd=True);c("display",ui,shown);c("selected",ui,[2,4]);c("save",ui,p,raw)
        key(ui,"z",cmd=True,shift=True);cell_value(ui,start,2,0,"",[0,0]);c("save",ui,p,want)
        return dict(inactive_grid_context_without_child=True,main_selection_undo_restored=True,redo_cell_focus=True)

def noop_identical(binary,run):
    raw,shown,start=t("fixture",HEAD+DELIM+ROW1+ROW1)
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        t("activate",ui,start,1,1,"中文");sel=direct_select(ui,start,1,1,"中文")
        open_menu(ui,"footer",start,1,1);choose(ui,"move-row-down")
        cell_value(ui,start,1,1,"中文",sel);t("grid",ui,start,3,2)
        key(ui,"z",cmd=True);c("display",ui,shown);c("no_write",p,raw,st)
        c("history_empty",ui,run);c("mode",ui,"editor",raw);c("exact",p,raw)
        return dict(identical_move_noop=True,selection_retained=sel,no_write_or_history=True)

def narrow_zoom_task(binary,run):
    tail=EOL+"- [ ] Duplicate task"+EOL+"+ [ ] Duplicate task"+EOL
    raw,shown,start=t("fixture",TABLE,tail)
    shown=shown.replace("- [ ] Duplicate task","Duplicate task").replace("+ [ ] Duplicate task","Duplicate task")
    want=raw.replace(ROW1+ROW2,ROW1+EMPTY+ROW2)
    with c("host",binary,run,raw,shown,size=(1120,860),scale=1.5,theme="dark",duration=300)as(ui,p,st):
        helper=runpy.run_path(str(Path(__file__).with_name("verify-live-edit.py")))
        code=H["bind"].__globals__["H"]
        helper["set_product_dark"].__globals__.update({k:code[k] for k in ("Inspector","node","until","key","screenshot")})
        helper["set_product_dark"](ui);c("mode",ui,"live",shown)
        ack=ui.rpc("window.resize",{"width":620,"height":720,"awaitFrame":True},timeout=25)
        assert ack.get("presented");ui.size=(620,720);c("idle",ui)
        g=t("grid",ui,start,3,2);t("activate",ui,start,1,1,"中文")
        child=cell_value(ui,start,1,1,"中文");x,y,w,h=child["rect"]
        event(ui,type="wheel",x=x+w/2,y=y+h/2,dy=120,precise=False,ctrl=True)
        until(lambda:node(ui,"zoom-indicator-label"),"actual Live zoom pill absent",seconds=2)
        c("idle",ui);t("grid",ui,start,3,2);m=open_menu(ui,"footer",start,1,1)
        x,y,w,h=m["rect"];assert 0<=x and 0<=y and w>0 and h>0 and x+w<=620 and y+h<=720,m
        screen(ui,run,"actual-narrow-dark-table-menu")
        # Actual outside wheel dismisses rather than permitting a stale
        # screen-relative pointer menu to remain over a scrolled row.
        vx,vy,vw,vh=actual(ui,"live-viewport")["rect"]
        outside=next((z for z in ((vx+5,vy+8),(vx+vw-6,vy+8),(vx+5,vy+vh-8),(vx+vw-6,vy+vh-8))
                          if not (x<=z[0]<=x+w and y<=z[1]<=y+h)),None)
        assert outside is not None,(m,[vx,vy,vw,vh])
        event(ui,type="wheel",x=outside[0],y=outside[1],dy=40,precise=True);closed(ui)
        c("no_write",p,raw,st)
        # Open current measured cell again; command changes actual table height.
        t("activate",ui,start,1,1,"中文");open_menu(ui,"footer",start,1,1);choose(ui,"row-below")
        cell_value(ui,start,2,0,"",[0,0]);t("grid",ui,start,4,2);c("save",ui,p,want)
        key(ui,"Escape");until(lambda:c("field",ui).get("focused"),"lost parent focus after new row")
        rownums=[i for i,l in enumerate(want.splitlines()) if l.startswith(("- [ ] ","+ [ ] "))]
        rects=[]
        for i in range(2):
            off=c("offset",ui,"Duplicate task",0,i)
            key(ui,"Home",cmd=True);c("selected",ui,[0,0]);cur=0
            while cur<off:
                key(ui,"Right");q=c("field",ui).get("selection")
                assert q and q[0]==q[1] and cur<q[1]<=off,(q,off);cur=q[1]
            a=until(lambda:c("field",ui).get("caret"),"task caret after changed table height")
            n=actual(ui,f"live-task-{rownums[i]}");xx,yy,ww,hh=n["rect"]
            assert abs(yy+hh/2-(a[1]+a[3]/2))<=max(hh,a[3])*.75 and xx+ww<=a[0]+3,(n,a)
            rects.append(n["rect"])
        xx,yy,ww,hh=rects[1];event(ui,type="tap",x=xx+ww/2,y=yy+hh/2)
        checked=want.replace("+ [ ] Duplicate task","+ [x] Duplicate task",1)
        c("save",ui,p,checked);screen(ui,run,"actual-second-task-after-row-insertion")
        key(ui,"z",cmd=True);c("save",ui,p,want);key(ui,"z",cmd=True);c("save",ui,p,raw)
        return dict(narrow_initial_grid=g,actual_zoom=True,menu_bounds=m["rect"],outside_wheel_dismiss=True,
                    shifted_duplicate_task_rects=rects,second_only_and_two_undo=True)

def tab_dismiss(binary,run):
    run.mkdir();other=run/"Other.md";other.write_bytes(BOM+b"Other text\r\n")
    raw,shown,start=t("fixture",TABLE)
    with c("host",binary,run/"native",raw,shown,extra=[other],duration=300)as(ui,p,st):
        t("activate",ui,start,1,1,"中文");open_menu(ui,"footer",start,1,1)
        bd=H["bind"].__globals__["BD"]
        tabkey=bd["actual_tab"](ui,other.name)
        # Native modal consumes the first outside click; subsequent click
        # selects the other tab only after the popup is gone.
        event(ui,type="tap",key=tabkey);closed(ui);c("tap_tab",ui,other.name)
        c("tap_tab",ui,"Actual.md");c("display",ui,shown)
        assert not menu_node(ui) and not dialog_node(ui)
        c("no_write",p,raw,st);assert other.read_bytes()==BOM+b"Other text\r\n"
        return dict(outside_tab_click_dismissed_menu=True,return_no_stale_popup=True,both_exact_files=True)

def native_limit_and_fallback(binary,run):
    run.mkdir()
    wide="|"+"|".join(" "+str(i)+" " for i in range(16))+"|"+EOL+"|"+"|".join([" --- "]*16)+"|"+EOL
    raw,shown,start=t("fixture",wide)
    with c("host",binary,run/"cap",raw,shown,duration=300)as(ui,p,st):
        t("grid",ui,start,1,16);t("activate",ui,start,0,0,"0")
        open_menu(ui,"footer",start,0,0)
        for n in ("column-left","column-right"):assert menu_item(ui,n).get("disabled")
        key(ui,"Escape");closed(ui);c("no_write",p,raw,st)
    raw="| A | B |"+EOL+"| --- | --- |"+EOL+"| ragged |"+EOL
    with c("host",binary,run/"fallback",raw,raw,allow_raw=True,duration=300)as(ui,p,st):
        actual(ui,"live-source-hint");assert not node(ui,"live-table-actions")
        x,y,w,h=c("field",ui)["rect"];event(ui,type="tap",button="secondary",x=x+15,y=y+15);c("idle",ui)
        assert not menu_node(ui);c("no_write",p,raw,st)
        screen(ui,run/"fallback","actual-raw-table-no-structure-menu")
    return dict(real_16_column_limit_disabled=True,unproved_ragged_no_new_structure_actions=True)


def instant_snapshot(ui,start,rows,cols):
    # One actual presented tree, not per-cell queries and not a settle wait.
    # No interpolation of stale widths/positions may create two active hits.
    prefix=f"live-table-cell-{start}-"
    nodes={n["key"]:n for n in ui.tree() if (n.get("key") or "").startswith(prefix)
        and n.get("role") in ("cell","columnheader") and n.get("opacity",1)>.5}
    assert len(nodes)==rows*cols,("old shape still interactive",len(nodes),rows,cols)
    rs=[[nodes[t("ck",start,r,k)]["rect"] for k in range(cols)]for r in range(rows)]
    for r,line in enumerate(rs):
        for k,(x,y,w,h) in enumerate(line):
            assert w>0 and h>0
            assert abs(x-rs[0][k][0])<=2 and abs(w-rs[0][k][2])<=2,(r,k,rs)
            if k:assert x>=line[k-1][0]+line[k-1][2]-2,(r,k,rs)
            assert abs(y-line[0][1])<=2 and abs(h-line[0][3])<=2,(r,k,rs)
    return rs

def rapid_column_hit(binary,run):
    raw,shown,start=t("fixture",TABLE)
    want,_,_=t("fixture","| B |"+EOL+"| ---: |"+EOL+"| 中文 |"+EOL+"| Tail |"+EOL)
    times=[]
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        t("activate",ui,start,2,0,"Same");open_menu(ui,"footer",start,2,0);choose(ui,"delete-column",True)
        cell_value(ui,start,2,0,"Tail",[0,0]);instant_snapshot(ui,start,3,1)
        c("save",ui,p,want);original_stamp=c("stamp",p)
        for i in range(3):
            key(ui,"z",cmd=True);tick=time.monotonic()
            grid=instant_snapshot(ui,start,3,2)
            measured=(time.monotonic()-tick)*1000
            selected_col=i%2;x,y,w,h=grid[0][selected_col]
            event(ui,type="tap",x=x+w/2,y=y+h/2)
            cell_value(ui,start,0,selected_col,"A" if selected_col==0 else "B")
            c("no_write",p,want,original_stamp)
            key(ui,"z",cmd=True,shift=True);first=time.monotonic()
            next_grid=instant_snapshot(ui,start,3,1)
            times.append(dict(iteration=i,undo_geometry=grid,first_snapshot_ms=measured,
                actual_hit=[x+w/2,y+h/2],matched_header=selected_col,redo_geometry=next_grid,
                redo_first_snapshot_ms=(time.monotonic()-first)*1000))
            cell_value(ui,start,2,0,"Tail",[0,0]);c("no_write",p,want,original_stamp)
        key(ui,"z",cmd=True);instant_snapshot(ui,start,3,2);c("save",ui,p,raw)
        c("mode",ui,"editor",raw);c("exact",p,raw)
        (run/"actual-first-frame-geometry.json").write_text(json.dumps(times,indent=2)+"\n")
        return dict(first_frame_grid_not_overlapping=True,rapid_actual_undo_redo_rounds=times,
                    correct_native_adjacent_cell_hit=True,exact_original_source=True)


def main():
    global H,T
    p=argparse.ArgumentParser();p.add_argument("binary",type=Path);p.add_argument("output",type=Path);p.add_argument("--case",action="append")
    a=p.parse_args();binary=a.binary.resolve();out=a.output.resolve();out.mkdir(parents=True,exist_ok=False);helpers=Path(__file__).parent
    H=runpy.run_path(str(helpers/"verify-live-code.py"));H["bind"].__globals__["HELPER_DIR"]=helpers;H["bind"](helpers)
    T=runpy.run_path(str(helpers/"verify-live-table.py"));T["main"].__globals__.update(H=H,HELPER_DIR=helpers)
    cases={k:(lambda b,r,v=v:verify_change(b,r,v))for k,v in specs().items()}
    cases.update({"S18-eof-navigation":eof_navigation,"S19-inactive-duplicate-context":inactive_context,
                  "S20-disabled-and-cancel":disabled_and_cancel,"S21-stale-external-confirmation":stale_external,
                  "S22-ime-pending-guards":input_guards,"S23-hidden-source-escape":hidden_source,
                  "S24-no-active-context":no_active_context,"S25-identical-noop":noop_identical,
                  "S26-narrow-zoom-task":narrow_zoom_task,"S27-tab-dismiss":tab_dismiss,
                  "S28-native-limit-and-fallback":native_limit_and_fallback,"S29-rapid-column-hit":rapid_column_hit})
    if a.case:cases={k:cases[k]for k in a.case}
    result={"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"cases":{},"failures":{}}
    for name,fn in cases.items():
        try:result["cases"][name]=fn(binary,out/name)
        except Exception as exc:result["failures"][name]=dict(error=repr(exc)[:1200],traceback=traceback.format_exc()[-8000:]);print("FAIL",name,repr(exc)[:400],flush=True)
        else:print(name,"PASS",flush=True)
        (out/"partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    result["complete_acceptance"]=len(result["cases"])==len(cases) and not result["failures"]
    (out/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    raise SystemExit(0 if result["complete_acceptance"] else 1)
if __name__=="__main__":main()
