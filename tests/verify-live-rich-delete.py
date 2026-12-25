#!/usr/bin/env python3
"""Actual W3b2c selected rich cell Delete/Cut; authored synthetic fixtures.
The old baseline must show real native child/selection and concrete refusal.
The new candidate binds exact source, one Undo/Redo, clipboard, real frame.
No position/source mutation via inspector; all edits are actual UI input.
"""
import argparse,hashlib,json,runpy,time,traceback
from pathlib import Path

EOL="\r\n";BOM=b"\xef\xbb\xbf";R={}
def bind(d):
    global R
    R=runpy.run_path(str(d/"verify-live-rich-cells.py"));R["bind"](d)
def c(n,*a,**kw):return R["c"](n,*a,**kw)
def t(n,*a,**kw):return R["t"](n,*a,**kw)
def s(n,*a,**kw):return R["s"](n,*a,**kw)
def r(n,*a,**kw):return R[n](*a,**kw)
def key(ui,k,**mods):c("key",ui,k,**mods)
def evt(ui,**args):c("event",ui,**args)
def screen(ui,run,name):c("screenshot",ui,run/(name+".png"))
def node(ui,k):return c("node",ui,k)
def actual(ui,k):return c("actual_node",ui,k)
def save(ui,p,raw):c("save",ui,p,raw)
def no_write(p,raw,st):c("no_write",p,raw,st)
def pending(ui):return actual(ui,"live-pending-cell")
def no_pending(ui):t("ensure_no_pending",ui)
def change(ui,op):
    if op=="Cut":key(ui,"x",cmd=True)
    else:key(ui,op)
def seed_sink(run):
    run.mkdir(parents=True)
    seed=run/"Seed.md";sink=run/"Clipboard.md"
    seed.write_bytes(BOM+b"KEEP");sink.write_bytes(BOM+b"target:\r\n")
    return seed,sink

def duplicate_fixture(authored,want):
    table=r("raw_table",[(authored,authored),(authored,authored)])
    raw,shown,start=t("fixture",table)
    row="| "+authored+" | "+authored+" |"+EOL
    new="| "+want+" | "+authored+" |"+EOL
    i=raw.rfind(row);assert i>=0 and raw.count(row)==2
    return raw,shown,start,raw[:i]+new+raw[i+len(row):]

def return_target(ui,shown):
    c("tap_tab",ui,"Actual.md");c("mode",ui,"live",shown)

def do_exact(binary,run,authored,visible,selected,desired,after,op,reverse,baseline=False,negative=False):
    raw,shown,start,want=duplicate_fixture(authored,desired)
    selected=selected[::-1] if reverse else selected
    lo,hi=sorted(selected);token=visible[lo:hi];assert token and after==visible[:lo]+visible[hi:]
    seed,sink=seed_sink(run)
    with c("host",binary,run/"native",raw,shown,extra=[seed,sink],duration=300)as(ui,p,st):
        c("seed",ui,seed);return_target(ui,shown)
        grid=t("grid",ui,start,3,2);r("focus",ui,start,visible,row=2,col=0)
        prior=r("select",ui,start,visible,*selected,row=2,col=0)
        assert len(token.encode())==abs(prior[0]-prior[1]);screen(ui,run,"actual-directed-before")
        no_write(p,raw,st);change(ui,op)
        if baseline or negative:
            if op=="Cut" or negative and not baseline:
                t("cell",ui,start,2,0,visible);t("selected",ui,start,2,0,prior);no_pending(ui);no_write(p,raw,st)
                screen(ui,run,"actual-refused-delete-original-selection")
                # A pure delete contributes no attempted new text. The same
                # strict refusal no longer creates a recovery lock or changes
                # clipboard/selection. Verify an actual mode transition.
                ui.tap("mode-preview");c("idle",ui);assert not node(ui,"input"),"refusal blocked mode change"
                c("mode",ui,"live",shown);t("cell",ui,start,2,0,visible);t("selected",ui,start,2,0,prior)
                c("consume_seed",ui,seed);c("exact",seed,"KEEP");return_target(ui,shown)
                t("cell",ui,start,2,0,visible);t("selected",ui,start,2,0,prior);no_write(p,raw,st)
            else:
                pending(ui);no_write(p,raw,st);key(ui,"s",cmd=True);no_write(p,raw,st)
                screen(ui,run,"actual-native-delete-protected-attempt")
                ui.tap("live-cell-copy-pending");c("clipboard_sink",ui,sink,after)
                c("tap_tab",ui,"Actual.md");pending(ui);ui.tap("live-cell-discard")
                t("cell",ui,start,2,0,visible);t("selected",ui,start,2,0,prior);no_pending(ui);no_write(p,raw,st)
            # Fresh target's untouched bytes and empty local history.
            key(ui,"z",cmd=True);c("idle",ui);no_write(p,raw,st)
            c("history_empty",ui,run,"actual-no-history-after-refusal");no_write(p,raw,st)
            return dict(grid=grid,original_direction=prior,old_markers_protected=True,baseline_gap=("COMPLETE_RICH_SELECTION_REFUSED" if baseline else None),no_write=True,clipboard_unchanged=op=="Cut" or negative and not baseline,attempt_exact=baseline and op!="Cut",refused_without_lock=negative and not baseline)
        n=t("cell",ui,start,2,0,after);caret=[len(visible[:lo].encode())]*2;t("selected",ui,start,2,0,caret);no_pending(ui)
        # Same-identity unselected fourth/first/second cell still renders the
        # original value. Exact bytes on save independently protect all peers.
        for rr,cc in ((1,0),(1,1),(2,1)):t("cell_label_contains",ui,start,rr,cc,visible)
        save(ui,p,want);screen(ui,run,"actual-selected-delete-exact-source")
        if op=="Cut":
            got=c("clipboard_sink",ui,sink,token);assert got=="target:"+token+EOL
            return_target(ui,shown);t("cell",ui,start,2,0,after);t("selected",ui,start,2,0,caret)
        else:
            c("consume_seed",ui,seed);c("exact",seed,"KEEP");return_target(ui,shown)
            t("cell",ui,start,2,0,after);t("selected",ui,start,2,0,caret)
        key(ui,"z",cmd=True);t("cell",ui,start,2,0,visible);t("selected",ui,start,2,0,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,2,0,after);t("selected",ui,start,2,0,caret);save(ui,p,want)
        screen(ui,run,"actual-one-source-undo-redo")
        c("mode",ui,"editor",want);c("exact",p,want);c("mode",ui,"live",shown)
        t("cell",ui,start,2,0,after);t("selected",ui,start,2,0,caret)
        return dict(grid=grid,selected_utf8=prior,post_selection=caret,exact_source=True,peer_identity=True,undo_redo=True,visible_only_clipboard=op=="Cut",clipboard_seed_preserved=op!="Cut",mode_roundtrip=True)


def empty_and_reopen(binary,run,reverse):
    authored="**中😀**";visible="中😀";table=r("raw_table",[(authored,"Peer")]);raw,shown,start=t("fixture",table)
    empty=raw.replace("| "+authored+" | Peer |","|  | Peer |",1)
    typed=empty.replace("|  | Peer |","| Q | Peer |",1)
    with c("host",binary,run,raw,shown)as(ui,p,st):
        r("focus",ui,start,visible);prior=t("select_all",ui,start,1,0,visible,reverse)
        key(ui,"Delete");t("cell",ui,start,1,0,"");t("selected",ui,start,1,0,[0,0]);save(ui,p,empty)
        evt(ui,type="type",text="Q");t("cell",ui,start,1,0,"Q");save(ui,p,typed)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"");save(ui,p,empty)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,visible);t("selected",ui,start,1,0,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"");save(ui,p,empty)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"Q");save(ui,p,typed)
        c("mode",ui,"editor",typed);screen(ui,run,"actual-preserved-cell-trivia")
    # Independent process with same actual file; no direct source injection.
    Inspector=R["bind"].__globals__["H"]["bind"].__globals__["H"]["Inspector"]
    with Inspector(binary,run/"reopened",[p],watching=False,autosave=False,size=(1120,860),duration=240)as(ui):
        ui.rpc("hello",timeout=45);c("mode",ui,"live",shown);t("grid",ui,start,2,2);t("cell_label_contains",ui,start,1,0,"Q");c("exact",p,typed);screen(ui,run,"actual-reopened-no-phantom-markers")
    return dict(empty_physical_padding_preserved=True,post_delete_typing=True,undo_redo_two_transactions=True,real_reopen=True)


def explicit_replacement(binary,run,which):
    raw,shown,start=r("fixture","**中😀**");want=raw.replace("**中😀**","**Q**",1)
    with c("host",binary,run,raw,shown)as(ui,p,st):
        r("focus",ui,start,"中😀");prior=t("select_all",ui,start,1,0,"中😀",True)
        if which=="paste":evt(ui,type="paste",text="Q")
        elif which=="type":evt(ui,type="type",text="Q")
        else:
            evt(ui,type="ime",preedit="Q",cursor=[1,1]);t("cell",ui,start,1,0,"Q");no_write(p,raw,st)
            # Explicit cut and save while composing do not steal hidden syntax.
            key(ui,"x",cmd=True);key(ui,"s",cmd=True);no_write(p,raw,st)
            evt(ui,type="ime",commit="Q")
        t("cell",ui,start,1,0,"Q");no_pending(ui);save(ui,p,want)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"中😀");t("selected",ui,start,1,0,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"Q");save(ui,p,want)
        return dict(explicit_non_delete_edit_preserves_markers=True,selected_undo=True)


def dark_wrapped(binary,run):
    value="中文ABC"*28;authored="**"+value+"**";table=r("raw_table",[(authored,"Short","尾"),("Other","Short","尾")],headers=("A","B","C"))
    raw,shown,start=t("fixture",table,after=EOL+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL+EOL+"After"+EOL)
    shown=shown.replace("- [ ] Same task","Same task")
    want=raw.replace(authored,"",1)
    with c("host",binary,run,raw,shown,size=(584,1100),scale=1.5,theme="dark",duration=300)as(ui,p,st):
        luma=r("actual_theme",ui,run,"dark",shown);before=t("grid",ui,start,3,3)
        r("focus",ui,start,value);key(ui,"Home",cmd=True);t("selected",ui,start,1,0,[0,0]);a=t("cell",ui,start,1,0,value)["caret"]
        key(ui,"End",cmd=True);t("selected",ui,start,1,0,[len(value.encode())]*2);b=t("cell",ui,start,1,0,value)["caret"]
        assert b[1]>a[1]+a[3],(a,b)
        prior=t("select_all",ui,start,1,0,value,True);screen(ui,run,"actual-dark-selected-complete-wrapped-run")
        key(ui,"Backspace");t("cell",ui,start,1,0,"");save(ui,p,want);after=t("grid",ui,start,3,3)
        assert after["cells"][1][0][3]<before["cells"][1][0][3],(before,after);screen(ui,run,"actual-dark-shrunken-row-after-delete")
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,value);t("selected",ui,start,1,0,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"");save(ui,p,want)
        key(ui,"Escape");c("until",lambda:c("field",ui).get("focused"),"parent focus after cell")
        rows=[i for i,l in enumerate(want.splitlines())if l.startswith("- [ ] Same task")];assert len(rows)==2
        q=actual(ui,f"live-task-{rows[1]}");x,y,w,h=q["rect"]
        vx,vy,vw,vh=actual(ui,"live-viewport")["rect"];assert vx<x+w/2<vx+vw and vy<y+h/2<vy+vh
        evt(ui,type="tap",x=x+w/2,y=y+h/2)
        at=want.rfind("- [ ] Same task");checked=want[:at]+want[at:].replace("- [ ] Same task","- [x] Same task",1)
        save(ui,p,checked);screen(ui,run,"actual-following-checkbox-identity")
        key(ui,"z",cmd=True);save(ui,p,want)
        return dict(real_dark_luma=luma,true_wrapped_carets=[a,b],single_delete_undo_redo=True,shrunk_row=True,following_task_exact=True)


def structure_after_delete(binary,run):
    row1=("pre **中😀** tail","`A`");row2=("Other","[Label](./target.md)")
    table=r("raw_table",[row1,row2]);raw,shown,start=t("fixture",table)
    post=raw.replace("pre **中😀** tail","pre  tail",1)
    formatted=post.replace("pre  tail","**pre**  tail",1)
    moved,_,_=t("fixture",r("raw_table",[row2,("**pre**  tail","`A`")]))
    with c("host",binary,run,raw,shown,duration=300)as(ui,p,st):
        r("focus",ui,start,"pre 中😀 tail");prior=r("select",ui,start,"pre 中😀 tail",6,4)
        key(ui,"Delete");t("cell",ui,start,1,0,"pre  tail");save(ui,p,post)
        sel=r("select",ui,start,"pre  tail",3,0);key(ui,"b",cmd=True);t("cell",ui,start,1,0,"pre  tail");save(ui,p,formatted)
        s("open_menu",ui,"footer",start,1,0);s("choose",ui,"move-row-down");t("cell",ui,start,2,0,"pre  tail");save(ui,p,moved)
        screen(ui,run,"actual-delete-format-structure-combined")
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"pre  tail");t("selected",ui,start,1,0,sel);save(ui,p,formatted)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"pre  tail");t("selected",ui,start,1,0,sel);save(ui,p,post)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"pre 中😀 tail");t("selected",ui,start,1,0,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);save(ui,p,post)
        key(ui,"z",cmd=True,shift=True);save(ui,p,formatted)
        key(ui,"z",cmd=True,shift=True);save(ui,p,moved)
        c("mode",ui,"editor",moved);c("exact",p,moved)
        return dict(three_independent_source_transactions=True,adjacent_code_link_preserved=True,exact_directed_undo_redo=True)


def stale_ime_external(binary,run):
    raw,shown,start=r("fixture","**甲乙**");newer=raw.replace("甲乙","丙丁",1)
    seed,sink=seed_sink(run)
    with c("host",binary,run/"native",raw,shown,extra=[seed,sink],watching=True,autosave=True,duration=300)as(ui,p,st):
        c("seed",ui,seed);return_target(ui,shown);r("focus",ui,start,"甲乙");prior=t("select_all",ui,start,1,0,"甲乙",True)
        evt(ui,type="ime",preedit="候",cursor=[3,3]);t("cell",ui,start,1,0,"候");no_write(p,raw,st)
        fresh=c("atomic_replace",p,newer);actual(ui,"external-conflict")
        key(ui,"x",cmd=True);key(ui,"s",cmd=True);no_write(p,newer,fresh)
        evt(ui,type="ime",preedit="");t("cell_label_contains",ui,start,1,0,"丙丁")
        c("until",lambda:not node(ui,"external-conflict"),"cancel did not adopt external")
        no_write(p,newer,fresh);c("consume_seed",ui,seed);c("exact",seed,"KEEP");return_target(ui,shown)
        r("focus",ui,start,"丙丁");now=t("select_all",ui,start,1,0,"丙丁",True);key(ui,"Delete");t("cell",ui,start,1,0,"");want=newer.replace("**丙丁**","",1);save(ui,p,want)
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"丙丁");t("selected",ui,start,1,0,now);save(ui,p,newer)
        return dict(ime_external_newer_never_overwritten=True,old_seed_preserved=True,expected_after_adopting_current_source=True,original_selection_length=len(prior))


def duplicate_tables_and_tab(binary,run):
    token='[中😀](./target.md "title")';table=r("raw_table",[(token,"Peer")]);before="Before"+EOL*2
    raw=before+table+EOL+table+EOL+"After"+EOL
    shown=before+EOL+EOL+EOL+EOL+"After"+EOL
    start1=len(before.encode());start2=start1+len((table+EOL).encode())
    at=raw.rfind(token);want=raw[:at]+raw[at+len(token):]
    run.mkdir(parents=True);peer=run/"Peer.md";sink=run/"Clipboard.md";peer.write_bytes(BOM+raw.encode());sink.write_bytes(BOM+b"target:\r\n")
    with c("host",binary,run/"native",raw,shown,extra=[peer,sink],duration=300)as(ui,p,st):
        t("grid",ui,start1,2,2);t("grid",ui,start2,2,2);r("focus",ui,start2,"中😀");prior=t("select_all",ui,start2,1,0,"中😀",True)
        key(ui,"x",cmd=True);t("cell",ui,start2,1,0,"");t("selected",ui,start2,1,0,[0,0]);save(ui,p,want);t("cell_label_contains",ui,start1,1,0,"中😀")
        assert c("clipboard_sink",ui,sink,"中😀")=="target:中😀"+EOL
        c("tap_tab",ui,peer.name);c("mode",ui,"live",shown);t("grid",ui,start1,2,2);t("grid",ui,start2,2,2);c("exact",peer,raw)
        return_target(ui,shown);t("cell",ui,start2,1,0,"");key(ui,"z",cmd=True);t("cell",ui,start2,1,0,"中😀");t("selected",ui,start2,1,0,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start2,1,0,"");save(ui,p,want);c("exact",peer,raw);screen(ui,run,"actual-duplicate-table-tab-owner")
        return dict(second_table_only=True,unrelated_tab_exact=True,visible_clipboard_only=True,one_undo_redo=True)


def verbatim_selected_marker_protected(binary,run):
    raw,shown,start=r("fixture","**word**");seed,sink=seed_sink(run)
    with c("host",binary,run/"native",raw,shown,extra=[seed,sink],duration=240)as(ui,p,st):
        c("seed",ui,seed);return_target(ui,shown);c("mode",ui,"editor",raw)
        at=c("offset",ui,"**word**",1);c("pointer",ui,at);key(ui,"Left",shift=True);c("selected",ui,[at,at-1])
        c("mode",ui,"live",shown);t("cell",ui,start,1,0,"**word**");t("selected",ui,start,1,0,[1,0]);actual(ui,"live-table-hint")
        key(ui,"Delete");key(ui,"x",cmd=True);t("cell",ui,start,1,0,"**word**");t("selected",ui,start,1,0,[1,0]);no_pending(ui);no_write(p,raw,st)
        screen(ui,run,"actual-verbatim-selected-marker-readonly")
        c("consume_seed",ui,seed);c("exact",seed,"KEEP");return_target(ui,shown);c("mode",ui,"editor",raw);c("selected",ui,[at,at-1]);c("exact",p,raw)
        return dict(raw_markers_not_a_delete_target=True,original_source_direction=True,clipboard_seed_preserved=True)


def collapsed_final_glyph_protected(binary,run):
    # The exact physical one-grapheme Delete intent is now authority for
    # the complete certified mark, not unbounded implicit marker surgery.
    raw,shown,start=r("fixture","**X**");want=raw.replace("| **X** | Peer |","|  | Peer |")
    assert raw!=want
    with c("host",binary,run,raw,shown,duration=240)as(ui,p,st):
        r("focus",ui,start,"X");key(ui,"End",cmd=True);t("selected",ui,start,1,0,[1,1]);key(ui,"Backspace")
        t("cell",ui,start,1,0,"");t("selected",ui,start,1,0,[0,0]);no_pending(ui);save(ui,p,want)
        screen(ui,run,"actual-collapsed-complete-run-exact")
        key(ui,"z",cmd=True);t("cell",ui,start,1,0,"X");t("selected",ui,start,1,0,[1,1]);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"");t("selected",ui,start,1,0,[0,0]);save(ui,p,want)
        return dict(collapsed_certified_whole_run_delete=True,exact_source=True,one_undo_redo=True)


def bare_single_column_protected(binary,run):
    table="| A |"+EOL+"| --- |"+EOL+"**X**"+EOL
    raw,shown,start=t("fixture",table);seed,sink=seed_sink(run)
    with c("host",binary,run/"native",raw,shown,extra=[seed,sink],duration=240)as(ui,p,st):
        c("seed",ui,seed);return_target(ui,shown);t("grid",ui,start,2,1);r("focus",ui,start,"X");prior=t("select_all",ui,start,1,0,"X",True)
        key(ui,"x",cmd=True);t("cell",ui,start,1,0,"X");t("selected",ui,start,1,0,prior);no_pending(ui);no_write(p,raw,st)
        c("consume_seed",ui,seed);c("exact",seed,"KEEP");return_target(ui,shown);t("selected",ui,start,1,0,prior)
        key(ui,"Delete");no_pending(ui);no_write(p,raw,st);screen(ui,run,"actual-table-shape-deletion-refused-without-lock")
        t("cell",ui,start,1,0,"X");t("selected",ui,start,1,0,prior);t("grid",ui,start,2,1);no_write(p,raw,st)
        # Same active native child, immediately after refused Delete: a
        # normal keystroke must still edit the intended rich cell.
        key(ui,"End",cmd=True);evt(ui,type="type",text="Q");t("cell",ui,start,1,0,"XQ");no_pending(ui)
        c("mode",ui,"editor",raw.replace("**X**","**XQ**",1));key(ui,"z",cmd=True);c("display",ui,raw);save(ui,p,raw)
        c("mode",ui,"live",shown);r("focus",ui,start,"X");t("select_all",ui,start,1,0,"X",True)
        c("consume_seed",ui,seed);c("exact",seed,"KEEP");return_target(ui,shown)
        t("cell",ui,start,1,0,"X");t("selected",ui,start,1,0,prior)
        c("history_empty",ui,run);c("mode",ui,"live",shown);no_pending(ui);no_write(p,raw,st)
        c("mode",ui,"preview");c("mode",ui,"live",shown);t("grid",ui,start,2,1)
        return dict(original_single_column_identity=True,clipboard_seed_preserved=True,exact_source=True,refused_without_lock=True,mode_roundtrip=True)


def main():
    p=argparse.ArgumentParser();p.add_argument("binary",type=Path);p.add_argument("output",type=Path);p.add_argument("--helper-dir",type=Path,default=Path(__file__).parent);p.add_argument("--expected-version",required=True);p.add_argument("--baseline",action="store_true");p.add_argument("--case",action="append");a=p.parse_args();bind(a.helper_dir)
    out=a.output.resolve();out.mkdir(parents=True,exist_ok=False);cases={}
    wrappers={"bold":("**","**"),"italic":("*","*"),"strike":("~~","~~"),"code":("`","`"),"link":("[",'](https://example.invalid "title")')}
    for name,(open_,close) in wrappers.items():
        authored="pre "+open_+"中😀"+close+" tail";visible="pre 中😀 tail"
        for op in ("Delete","Backspace","Cut"):
            for reverse in ((op!="Delete",)if a.baseline else (False,True)):
                k=f"{name}-{op.lower()}-{'reverse'if reverse else'forward'}"
                cases[k]=lambda b,run,authored=authored,visible=visible,op=op,reverse=reverse:do_exact(b,run,authored,visible,(4,6),"pre  tail","pre  tail",op,reverse,baseline=a.baseline)
    if not a.baseline:
        for name,body,vis,sel,want,after in [
            ("nested-inner","**前 *中😀* 后**","前 中😀 后",(2,4),"**前  后**","前  后"),
            ("nested-outer","**前 *中😀* 后**","前 中😀 后",(0,6),"",""),
            ("triple","***中😀***","中😀",(0,2),"",""),
            ("nested-link-whole",'[**Label**](./target.md "T")',"Label",(0,5),"",""),
            ("nested-link-inner",'[Before **X** After](./target.md "T")',"Before X After",(7,8),'[Before  After](./target.md "T")',"Before  After"),
            ("multi-whole",'**abc** [Label](./target.md "T")',"abc Label",(0,9),"",""),
            ("partial-survivor","**abc**__def__","abcdef",(1,6),"**a**","a"),
            ("code-internal-tick","``a`b``","a`b",(0,3),"",""),
            ("partial-link",'[Label](./target.md "T")',"Label",(1,3),'[Lel](./target.md "T")',"Lel"),
        ]:
            for op in ("Delete","Cut"):
                cases[f"{name}-{op.lower()}"]=lambda b,run,body=body,vis=vis,sel=sel,want=want,after=after,op=op:do_exact(b,run,body,vis,sel,want,after,op,True)
        for name,body,vis,sel in [("partial-cross","**abcd**_efgh_","abcdefgh",(3,5)),("grammar-seam","a**gone**__b__","agoneb",(1,5))]:
            for op in ("Backspace","Cut"):
                after=vis[:sel[0]]+vis[sel[1]:]
                cases[f"refuse-{name}-{op.lower()}"]=lambda b,run,body=body,vis=vis,sel=sel,after=after,op=op:do_exact(b,run,body,vis,sel,body,after,op,True,negative=True)
        cases["empty-edit-reopen"]=lambda b,run:empty_and_reopen(b,run,True)
        cases["dark-wrapped-task"]=dark_wrapped
        cases["structure-after-delete"]=structure_after_delete
        cases["stale-ime-external"]=stale_ime_external
        cases["duplicate-tables-tab-owner"]=duplicate_tables_and_tab
        cases["verbatim-marker-protected"]=verbatim_selected_marker_protected
        cases["collapsed-last-glyph-protected"]=collapsed_final_glyph_protected
        cases["bare-single-column-protected"]=bare_single_column_protected
        for which in ("paste","type","ime"):
            cases[f"non-delete-{which}"]=lambda b,run,which=which:explicit_replacement(b,run,which)
    universe=set(cases)
    if a.case:cases={k:cases[k]for k in a.case}
    res=dict(binary_sha256=hashlib.sha256(a.binary.read_bytes()).hexdigest(),baseline=a.baseline,cases={},failures={},selected=list(cases))
    for name,fn in cases.items():
        try:
            j=fn(a.binary.resolve(),out/name);j["actual_startup"]=r("startup_records",out/name,a.expected_version);res["cases"][name]=j
        except Exception as exc:res["failures"][name]=dict(error=repr(exc),traceback=traceback.format_exc());print("FAIL",name,repr(exc),flush=True)
        else:print(name,"BASELINE_RED_CONFIRMED" if a.baseline else "PASS",flush=True)
        (out/"partial.json").write_text(json.dumps(res,ensure_ascii=False,indent=2)+"\n")
    okay=not res["failures"]and len(res["cases"])==len(cases)
    res["complete_acceptance"]=okay and not a.baseline and set(cases)==universe
    res["baseline_complete"]=okay and a.baseline and set(cases)==universe
    (out/"result.json").write_text(json.dumps(res,ensure_ascii=False,indent=2)+"\n")
    raise SystemExit(0 if okay else 1)
if __name__=="__main__":main()
