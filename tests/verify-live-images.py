#!/usr/bin/env python3
"""W3c1 actual native image acceptance. Authored synthetic assets/source only.
A baseline red is actual Preview pixels and Live raw source, not an absent process.
The candidate must demonstrate real pixels, native commands, exact source bytes.
"""
import argparse,contextlib,hashlib,json,runpy,time,traceback
from pathlib import Path
from PIL import Image,ImageDraw
BOM=b"\xef\xbb\xbf";EOL="\r\n";H={}
PALETTE_A=((191,34,156),(23,176,181))
PALETTE_B=((47,191,63),(224,89,24))

def bind(d):
    global H
    H=runpy.run_path(str(d/"verify-live-code.py"))
    H["bind"].__globals__["HELPER_DIR"]=d;H["bind"](d)
def c(n,*a,**kw):return H[n](*a,**kw)
def key(ui,k,**mods):c("key",ui,k,**mods)
def evt(ui,**args):c("event",ui,**args)
def node(ui,k):return c("node",ui,k)
def actual(ui,k):return c("actual_node",ui,k)
def screen(ui,run,name):c("screenshot",ui,run/(name+".png"))
def assets(run):
    run.mkdir(parents=True)
    (run/"assets").mkdir()
    def png(name,colors,w,h):
        im=Image.new("RGB",(w,h),colors[0]);d=ImageDraw.Draw(im)
        d.rectangle((w//2,0,w-1,h-1),fill=colors[1])
        im.save(run/"assets"/name)
    png("a.png",PALETTE_A,192,96);png("another image.png",PALETTE_B,144,108)
    (run/"assets"/"b.svg").write_text('<svg xmlns="http://www.w3.org/2000/svg" width="144" height="108"><rect width="72" height="108" fill="#2fbf3f"/><rect x="72" width="72" height="108" fill="#e05918"/></svg>')
    (run/"assets"/"corrupt.png").write_bytes(b"not a PNG")
def digest_assets(run):
    return {p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in (run/"assets").iterdir() if p.is_file()}
@contextlib.contextmanager
def host(binary,run,raw,*,extra=(),size=(1120,860),scale=1,watching=False,state=None,existing=False):
    if not existing:assets(run)
    p=run/"Actual.md"
    if not existing:p.write_bytes(BOM+raw.encode())
    st=c("stamp",p);h=digest_assets(run)
    Inspector=H["bind"].__globals__["H"]["Inspector"]
    with Inspector(binary,run/("reopen-host" if existing else "host"),[p,*extra],watching=watching,autosave=False,state=state,size=size,scale=scale,duration=300)as(ui):
        ui.rpc("hello",timeout=45)
        if extra:c("tap_tab",ui,"Actual.md")
        yield ui,p,st
    assert digest_assets(run)==h,"editing document altered an image asset"
def paint(ui,run,name,rect,colors,threshold=40):
    # Actual presented screenshot inside the resolved native element, not merely
    # a role/label or dimensions. Synthetic saturated halves uniquely identify the asset.
    image,path=H["bind"].__globals__["H"]["image_rect"](ui,run,name,rect)
    rgb=image.convert("RGB")
    counts=[sum(all(abs(p[i]-color[i])<=12 for i in range(3))for p in rgb.getdata())for color in colors]
    assert min(counts)>=threshold,(name,rect,counts)
    return dict(rect=rect,colors=counts,crop=path.name)
def preview_image(ui,alt):
    def get():
        ns=[n for n in ui.tree() if n.get("role")=="image" and n.get("label")==alt and n.get("opacity",1)>.5 and n["rect"][2]>50 and n["rect"][3]>35]
        return ns[0] if len(ns)==1 else None
    return c("until",get,"actual Preview image not ready: "+alt,seconds=20)
def baseline(binary,run,which):
    dest,alt,colors=(("assets/a.png","Picture A",PALETTE_A)if which=="png"else("assets/b.svg","图像 B",PALETTE_B))
    raw="Before"+EOL*2+f"![{alt}]({dest})"+EOL*2+"After"+EOL
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"preview");n=preview_image(ui,alt);evidence=paint(ui,run,"baseline-preview-painted",n["rect"],colors)
        screen(ui,run,"actual-preview")
        c("mode",ui,"live",raw);assert f"![{alt}]({dest})" in c("field",ui)["text"]
        assert node(ui,"live-source-hint") and not any((n.get("key")or"").startswith("live-image-")for n in ui.tree())
        screen(ui,run,"actual-live-raw")
        with Image.open(run/"actual-live-raw.png")as shot:
            rgb=shot.convert("RGB");counts=[sum(all(abs(p[i]-color[i])<=12 for i in range(3))for p in rgb.getdata())for color in colors]
            assert max(counts)<25,("old Live accidentally contains image pixels",counts)
        c("no_write",p,raw,st);key(ui,"z",cmd=True);c("idle",ui);c("no_write",p,raw,st)
        c("history_empty",ui,run,"actual-no-history");c("no_write",p,raw,st)
        return dict(baseline_gap="PREVIEW_REAL_IMAGE_LIVE_RAW",preview=evidence,live_colors=counts,original_exact=True,no_history=True)
def start(raw,token,occurrence=0):
    i=-1
    for _ in range(occurrence+1):i=raw.index(token,i+1)
    return len(raw[:i].encode())
def shown(raw,tokens):
    for token in tokens:raw=raw.replace(token,"",1)
    return raw
def picture(ui,run,at,colors,tag,ratio=None):
    n=actual(ui,f"live-image-picture-{at}")
    x,y,w,h=n["rect"];assert n.get("role")=="image"and w>30 and h>20,n
    if ratio is not None:assert abs(w/h-ratio)<.15*ratio,(n,ratio)
    return paint(ui,run,tag,n["rect"],colors)
def form(ui,at=None):
    if at is None:ui.tap("format-image")
    else:ui.tap(f"live-image-edit-{at}")
    actual(ui,"format-insert-dialog");actual(ui,"format-insert-label");actual(ui,"format-insert-destination")
def picture_form(ui,at,unavailable=False):
    # First actual pointer press on the visible portion of the object. The
    # explicit action row may be below the viewport for a tall diagram.
    name=f"live-image-{'unavailable' if unavailable else 'picture'}-{at}"
    n=actual(ui,name);v=actual(ui,"live-viewport")
    x,y,w,h=n["rect"];vx,vy,vw,vh=v["rect"]
    left,top=max(x,vx),max(y,vy);right,bottom=min(x+w,vx+vw),min(y+h,vy+vh)
    assert right-left>16 and bottom-top>16,(n,v)
    point=((left+right)/2,(top+bottom)/2);evt(ui,type="tap",x=point[0],y=point[1])
    actual(ui,"format-insert-dialog");actual(ui,"format-insert-label");actual(ui,"format-insert-destination")
    return dict(point=point,visible_rect=[left,top,right-left,bottom-top])
def field_write(ui,name,value):
    ui.tap("format-insert-"+name);key(ui,"a",cmd=True)
    if value:evt(ui,type="type",text=value)
    else:key(ui,"Backspace")
def closed(ui):c("until",lambda:not node(ui,"format-insert-dialog"),"image draft did not close")
def apply(ui):ui.tap("format-insert-submit");closed(ui)
def cancel(ui):ui.tap("format-insert-cancel");closed(ui)
def save(ui,p,raw):c("save",ui,p,raw)
def dark(ui,run,visible):
    z=runpy.run_path(str(HELPERS/"verify-live-cell-entry.py"));z["actual_theme"].__globals__["H"]=H
    return z["actual_theme"](ui,run,"dark",visible)
def table_helpers():
    t=runpy.run_path(str(HELPERS/"verify-live-table.py"));t["call"].__globals__["H"]=H;return t

def duplicate_edit(binary,run):
    first='![Same](assets/a.png "First title")';second="![Same](<assets/b.svg> 'Second title')"
    raw="Before"+EOL*2+first+EOL*2+second+EOL*2+"After"+EOL
    visible=shown(raw,[first,second]);a=start(raw,first);b=start(raw,second)
    changed="![新😀\\!](<assets/another image.png> 'Second title')"
    want=raw.replace(second,changed)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible)
        i=picture(ui,run,a,PALETTE_A,"first-picture",2);j=picture(ui,run,b,PALETTE_B,"second-picture",4/3)
        assert j["rect"][1]>i["rect"][1]+i["rect"][3],(i,j)
        direct=picture_form(ui,b);field_write(ui,"label","Not applied");field_write(ui,"destination","assets/a.png")
        c("no_write",p,raw,st);screen(ui,run,"draft-cancel");cancel(ui);c("no_write",p,raw,st)
        picture_form(ui,b);field_write(ui,"label","新😀!");field_write(ui,"destination","assets/another image.png")
        c("no_write",p,raw,st);apply(ui);save(ui,p,want)
        picture(ui,run,a,PALETTE_A,"first-preserved",2)
        picture(ui,run,b,PALETTE_B,"second-updated",4/3)
        screen(ui,run,"actual-edited-duplicate")
        key(ui,"z",cmd=True);save(ui,p,raw);picture(ui,run,b,PALETTE_B,"one-undo",4/3)
        key(ui,"z",cmd=True,shift=True);save(ui,p,want);picture(ui,run,b,PALETTE_B,"one-redo",4/3)
        c("mode",ui,"editor",want);c("mode",ui,"split",want);c("mode",ui,"preview")
        p1=preview_image(ui,"Same");paint(ui,run,"actual-preview-first-after-edit",p1["rect"],PALETTE_A)
        p2=preview_image(ui,"新😀!");paint(ui,run,"actual-preview-second-after-edit",p2["rect"],PALETTE_B)
        c("mode",ui,"live",visible)
        picture(ui,run,b,PALETTE_B,"mode-roundtrip-picture",4/3);c("exact",p,want)
    with host(binary,run,want,existing=True)as(ui,p,st):
        c("mode",ui,"live",visible);picture(ui,run,a,PALETTE_A,"reopen-first",2);picture(ui,run,b,PALETTE_B,"reopen-second",4/3);c("exact",p,want)
    return dict(duplicate_identity=True,direct_first_visible_picture_click=direct,existing_title_and_angle_bytes=True,document_reopened=True,undo_redo=True,actual_initial=[i,j],actual_preview_pixels_after_edit=True)

def image_only_eof(binary,run):
    raw="![A](assets/a.png)";want="![新](assets/a.png)"
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live","");picture(ui,run,0,PALETTE_A,"image-only-before",2)
        ui.tap("input");key(ui,"Home",cmd=True);c("selected",ui,[0,0]);key(ui,"Enter")
        actual(ui,"format-insert-dialog");field_write(ui,"label","新");apply(ui);save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        ui.tap("live-image-remove-0");c("display",ui,"");c("until",lambda:not node(ui,"live-image-0"),"native image reference not removed");save(ui,p,"")
        key(ui,"z",cmd=True);save(ui,p,want);picture(ui,run,0,PALETTE_A,"remove-undo",2)
        key(ui,"z",cmd=True,shift=True);save(ui,p,"");screen(ui,run,"empty-document")
        return dict(keyboard_enter=True,image_only_empty_caret=True,remove_reference_only=True,undo_redo=True)

def unavailable_noop(binary,run):
    tokens=["![Missing](assets/missing.png)","![Broken](assets/corrupt.png)","![Disabled](https://example.test/never.png)","![Blocked](../not-allowed.png)"]
    raw="Before"+EOL*2+(EOL*2).join(tokens)+EOL*2+"After"+EOL;visible=shown(raw,tokens)
    with host(binary,run,raw,size=(1120,1120))as(ui,p,st):
        c("mode",ui,"live",visible)
        at=[start(raw,t)for t in tokens]
        for i in at:actual(ui,f"live-image-unavailable-{i}")
        c("until",lambda:(node(ui,f"live-image-state-{at[1]}")or{}).get("text")=="Image could not be decoded","actual corrupt asset terminal error",seconds=20)
        assert (node(ui,f"live-image-state-{at[2]}")or{}).get("text")=="Remote image disabled"
        assert (node(ui,f"live-image-state-{at[3]}")or{}).get("text")=="Image unavailable"
        screen(ui,run,"actual-unavailable-states")
        form(ui,at[0]);apply(ui);c("no_write",p,raw,st)
        for dest in ("../escape.png","file:///tmp/denied.png","assets/nonexistent.png"):
            form(ui,at[0]);field_write(ui,"destination",dest);ui.tap("format-insert-submit")
            actual(ui,"format-insert-error");c("no_write",p,raw,st);cancel(ui)
        c("history_empty",ui,run,"actual-no-draft-history");c("no_write",p,raw,st)
        direct=picture_form(ui,at[0],unavailable=True);field_write(ui,"label","Missing new");apply(ui);want=raw.replace(tokens[0],"![Missing new](assets/missing.png)",1);save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(actual_missing_failed_disabled_blocked=True,invalid_destination_protected=True,noop_no_history=True,unchanged_missing_path_alt_allowed=True,direct_placeholder_click=direct)

def insert_toolbar(binary,run):
    raw="Before"+EOL*2+"After"+EOL
    want="Before"+EOL*2+"![中\\!](<assets/a.png>)"+EOL*2+"After"+EOL
    token="![中\\!](<assets/a.png>)";i=start(want,token)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",raw)
        ui.tap("input");key(ui,"Home",cmd=True);key(ui,"Down");key(ui,"Home")
        n=c("field",ui);assert n["selection"][0]==n["selection"][1],n
        form(ui);field_write(ui,"label","中!");field_write(ui,"destination","assets/a.png")
        c("no_write",p,raw,st);apply(ui);save(ui,p,want)
        c("display",ui,shown(want,[token]));picture(ui,run,i,PALETTE_A,"actual-inserted-picture",2);screen(ui,run,"actual-toolbar-standalone-insertion")
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        picture(ui,run,i,PALETTE_A,"insert-redo",2)
        return dict(blank_line_native_insertion=True,exact_crlf_and_bom=True,one_undo_redo=True)

def compose(binary,run):
    token="![A](assets/a.png)";raw="Before"+EOL*2+token+EOL*2+"After";i=start(raw,token)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",shown(raw,[token]));form(ui,i)
        ui.tap("format-insert-label");key(ui,"a",cmd=True)
        evt(ui,type="ime",preedit="中",cursor=[3,3]);c("no_write",p,raw,st)
        screen(ui,run,"actual-ime-preedit-draft")
        evt(ui,type="ime",commit="中文😀");c("no_write",p,raw,st);apply(ui)
        want=raw.replace("![A]","![中文😀]",1);save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(ime_private_draft_no_original_write=True,exact_commit=True,one_undo_redo=True)

def stale_external(binary,run):
    token="![A](assets/a.png)";raw="Before"+EOL*2+token+EOL*2+"After"
    newer=raw.replace("![A](assets/a.png)","![B](assets/b.svg)");i=start(raw,token)
    with host(binary,run,raw,watching=True)as(ui,p,st):
        c("mode",ui,"live",shown(raw,[token]));form(ui,i);field_write(ui,"label","Draft")
        c("no_write",p,raw,st)
        fresh=H["bind"].__globals__["BD"]["atomic_replace"](p,newer)
        actual(ui,"format-insert-stale")
        n=actual(ui,"format-insert-submit");assert n.get("disabled"),n
        screen(ui,run,"actual-stale-form-kept")
        ui.tap("format-insert-label");key(ui,"Enter")
        actual(ui,"format-insert-stale");c("no_write",p,newer,fresh)
        cancel(ui);picture(ui,run,i,PALETTE_B,"external-new-picture",4/3);c("exact",p,newer)
        return dict(external_supersedes_old_certificate=True,stale_private_draft_visible=True,no_overwrite=True)

def protected_clipboard(binary,run):
    token="![A](assets/a.png)";raw="Before"+EOL*2+token+EOL*2+"After";visible=shown(raw,[token])
    seed=run.parent/(run.name+"-Seed.md");seed.write_bytes(BOM+b"KEEP")
    with host(binary,run,raw,extra=[seed])as(ui,p,st):
        c("seed",ui,seed);c("tap_tab",ui,"Actual.md");c("mode",ui,"live",visible)
        ui.tap("input");key(ui,"a",cmd=True);prior=c("field",ui)["selection"];assert prior[0]!=prior[1]
        # #172: after #148 a certified selection of the complete visible document
        # (Before + whole image object + After) is a supported Cut. Copy keeps
        # the source; Cut removes the whole document, puts the complete Markdown
        # (including the hidden object source) on the clipboard, and one Undo/Redo
        # restores/reapplies it exactly. Partial-object guards live elsewhere.
        key(ui,"c",cmd=True);c("selected",ui,prior);c("no_write",p,raw,st)
        key(ui,"x",cmd=True);c("idle",ui)
        c("display",ui,"");c("selected",ui,[0,0]);assert not node(ui,"live-pending")
        save(ui,p,"")
        screen(ui,run,"actual-complete-image-cut-emptied-document")
        c("tap_tab",ui,seed.name);c("mode",ui,"editor","KEEP")
        ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True);c("idle",ui)
        pasted=c("field",ui)["text"]
        assert pasted.replace("\r\n","\n")==("KEEP"+raw).replace("\r\n","\n"),("clipboard did not retain complete Markdown",pasted)
        key(ui,"z",cmd=True);c("display",ui,"KEEP");save(ui,seed,"KEEP")
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live","")
        key(ui,"z",cmd=True);c("display",ui,visible);c("selected",ui,prior);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);c("display",ui,"");c("selected",ui,[0,0]);save(ui,p,"")
        return dict(complete_document_cut_accepted=True,clipboard_kept_complete_markdown=pasted,one_undo_redo=True)

def dense_narrow(binary,run):
    token="![A](assets/a.png)";table="| A | B |"+EOL+"| --- | --- |"+EOL+"| Same | Same |"+EOL
    tail="- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    raw="Before"+EOL*2+token+EOL*2+table+EOL+tail+EOL+"After"
    visible=shown(raw,[token,table]).replace("- [ ] Same task","Same task")
    # Native table convention preserves its final EOL as the host's empty row.
    visible=visible.replace("Before"+EOL*4,"Before"+EOL*4,1)
    visible=shown(raw,[token]).replace(table,EOL,1).replace("- [ ] Same task","Same task")
    i=start(raw,token);t=start(raw,table);T=table_helpers()
    with host(binary,run,raw,size=(1120,1020),scale=1.5)as(ui,p,st):
        c("mode",ui,"live",visible);luma=dark(ui,run,visible)
        picture(ui,run,i,PALETTE_A,"actual-dark-image",2)
        before=T["grid"](ui,t,2,2);ack=ui.rpc("window.resize",{"width":620,"height":1000,"awaitFrame":True},timeout=25);assert ack.get("presented");ui.size=(620,1000)
        picture(ui,run,i,PALETTE_A,"actual-narrow-image",2)
        after=T["grid"](ui,t,2,2);assert after["table"][2]<=before["table"][2]+3
        T["activate"](ui,t,1,1,"Same");evt(ui,type="type",text="Q")
        # Actual keyboard input from first cell click; verify only selected physical second cell changed.
        cell=T["cell"](ui,t,1,1);new=cell["text"];assert new.replace("Q","",1)=="Same"
        want=raw.replace("| Same | Same |","| Same | "+new+" |",1);save(ui,p,want)
        key(ui,"Escape");c("until",lambda:c("field",ui).get("focused"),"image/table main focus return")
        rows=[r for r,line in enumerate(want.splitlines())if line.startswith("- [ ] Same task")];assert len(rows)==2
        q=actual(ui,f"live-task-{rows[1]}");x,y,w,h=q["rect"]
        vx,vy,vw,vh=actual(ui,"live-viewport")["rect"];assert vx<x+w/2<vx+vw and vy<y+h/2<vy+vh
        evt(ui,type="tap",x=x+w/2,y=y+h/2)
        at=want.rfind("- [ ] Same task");checked=want[:at]+want[at:].replace("- [ ] Same task","- [x] Same task",1)
        save(ui,p,checked);screen(ui,run,"actual-second-task-after-image-and-grid")
        key(ui,"z",cmd=True);save(ui,p,want);key(ui,"z",cmd=True);save(ui,p,raw)
        return dict(real_dark_luma=luma,narrow_layout=True,adjacent_table_cell_owner=True,duplicate_task_owner=True,undo_redo=True)

def source_escape(binary,run):
    token="![A](assets/a.png)";raw="Before"+EOL*2+token+EOL*2+"After";i=start(raw,token)
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",shown(raw,[token]))
        ui.tap(f"live-image-source-{i}");c("display",ui,raw)
        c("selected",ui,[i,i+len(token.encode())]);c("no_write",p,raw,st)
        c("mode",ui,"live",shown(raw,[token]));picture(ui,run,i,PALETTE_A,"source-escape-return",2)
        return dict(exact_source_token_selection=True,source_return=True,no_write=True)

def unsupported_mixed(binary,run):
    raw="Before ![A](assets/a.png) suffix"+EOL*2+"![B][ref]"+EOL*2+"[ref]: assets/a.png"+EOL
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",raw);actual(ui,"live-source-hint")
        assert not any((x.get("key")or"").startswith("live-image-")for x in ui.tree())
        c("no_write",p,raw,st);screen(ui,run,"actual-unsupported-raw-source")
        return dict(mixed_and_reference_raw=True,unchanged=True)
def hidden_source_escape(binary,run):
    token="![A](assets/a.png)";raw="Before"+EOL*2+token+EOL*2+"After";i=start(raw,token);visible=shown(raw,[token])
    with host(binary,run,raw)as(ui,p,st):
        c("mode",ui,"live",visible)
        settings=runpy.run_path(str(HELPERS/"verify-live-table-structure.py"))
        settings["c"].__globals__["H"]=H
        ui.tap("more");ui.tap("settings");actual(ui,"settings-content")
        settings["settings_click"](ui,"source",False)
        pref=run/"host/state/view-modes-v1";expected=b"nomder-view-modes-v1 source=0 live=1 split=1 preview=1\n"
        c("until",lambda:pref.is_file()and pref.read_bytes()==expected,"normal Source preference not hidden")
        ui.tap("settings-back");c("until",lambda:not node(ui,"settings-back") and not node(ui,"mode-editor"),"normal Source entry still shown")
        form(ui,i);field_write(ui,"label","New");apply(ui)
        want=raw.replace("![A]","![New]",1);save(ui,p,want)
        ui.tap(f"live-image-source-{i}");c("display",ui,want);assert node(ui,"mode-editor")
        c("selected",ui,[i,i+len("![New](assets/a.png)".encode())])
        key(ui,"z",cmd=True);c("display",ui,raw);save(ui,p,raw)
        key(ui,"z",cmd=True,shift=True);c("display",ui,want);save(ui,p,want)
        c("mode",ui,"live",visible);c("until",lambda:not node(ui,"mode-editor"),"temporary Source escape preference did not restore")
        assert pref.read_bytes()==expected;picture(ui,run,i,PALETTE_A,"source-hidden-return",2)
        return dict(normal_source_hidden=True,exact_image_escape=True,undo_redo_through_source=True,unchanged_mode_preference=True)

def multi_document(binary,run):
    token="![Same](assets/a.png)";raw=token+EOL;second=run.parent/(run.name+"-other")
    assets(second);(second/"assets/a.png").write_bytes((second/"assets/another image.png").read_bytes())
    other=second/"Sibling.md";other.write_bytes(BOM+raw.encode());h=digest_assets(second)
    with host(binary,run,raw,extra=[other])as(ui,p,st):
        c("mode",ui,"live",EOL);picture(ui,run,0,PALETTE_A,"first-document-same-path",2)
        c("tap_tab",ui,"Sibling.md");c("mode",ui,"live",EOL);picture(ui,run,0,PALETTE_B,"second-document-same-path",4/3)
        form(ui,0);field_write(ui,"label","Only sibling");apply(ui);want=raw.replace("![Same]","![Only sibling]");save(ui,other,want)
        c("tap_tab",ui,"Actual.md");c("mode",ui,"live",EOL);picture(ui,run,0,PALETTE_A,"first-document-still-correct",2);c("no_write",p,raw,st)
        c("tap_tab",ui,"Sibling.md");c("mode",ui,"live",EOL);c("exact",other,want);picture(ui,run,0,PALETTE_B,"second-document-still-correct",4/3)
    assert digest_assets(second)==h
    return dict(doc_scoped_path_and_pixels=True,edited_only_sibling=True,assets_untouched=True)

def lexical_fence(binary,run):
    outer=run.parent/(run.name+"-outside.png");Image.new("RGB",(111,89),(157,29,213)).save(outer)
    assets(run);(run/"assets"/"escape.png").symlink_to(outer)
    token="![Symlink](assets/escape.png)";raw=token+EOL;(run/"Actual.md").write_bytes(BOM+raw.encode())
    with host(binary,run,raw,existing=True)as(ui,p,st):
        c("mode",ui,"live",EOL);actual(ui,"live-image-unavailable-0")
        assert (node(ui,"live-image-state-0")or{}).get("text")=="Image unavailable"
        assert not node(ui,"live-image-picture-0")
        form(ui,0);field_write(ui,"destination","assets/escape.png");field_write(ui,"label","Same inaccessible reference");apply(ui)
        want="![Same inaccessible reference](assets/escape.png)"+EOL;save(ui,p,want)
        assert not node(ui,"live-image-picture-0");c("mode",ui,"editor",want);c("exact",p,want)
        return dict(escaping_symlink_not_loaded=True,existing_inaccessible_path_preserved=True,source_exact=True)

def long_scroll(binary,run):
    token="![Deep](assets/a.png)";prefix="".join(f"Paragraph {i:02d}"+EOL*2 for i in range(30))
    raw=prefix+token+EOL*2+"After"+EOL;visible=shown(raw,[token]);i=start(raw,token)
    with host(binary,run,raw,size=(1050,680))as(ui,p,st):
        c("mode",ui,"live",visible)
        def hit():
            n=node(ui,f"live-image-edit-{i}");v=node(ui,"live-viewport")
            if not n or not v:return None
            x,y,w,h=n["rect"];vx,vy,vw,vh=v["rect"]
            return n if vx<x+w/2<vx+vw and vy<y+h/2<vy+vh else None
        for _ in range(18):
            if hit():break
            x,y,w,h=actual(ui,"live-viewport")["rect"];evt(ui,type="wheel",x=x+w/2,y=y+h*.65,dy=-350,precise=True);c("idle",ui)
        assert hit(),"deep native image editor never scrolled into actual hit region"
        n=hit();x,y,w,h=n["rect"];evt(ui,type="tap",x=x+w/2,y=y+h/2)
        actual(ui,"format-insert-dialog");field_write(ui,"label","Deep edited");apply(ui);want=raw.replace("![Deep]","![Deep edited]");save(ui,p,want)
        key(ui,"z",cmd=True);save(ui,p,raw);key(ui,"z",cmd=True,shift=True);save(ui,p,want)
        return dict(long_document_scrolled_native_hit=True,exact_source_edit=True,undo_redo=True)

def rapid_reflow(binary,run):
    token="![A](assets/a.png)";raw="Before"+EOL*2+token+EOL*2+"- [ ] Same task"+EOL+"- [ ] Same task"+EOL
    visible=shown(raw,[token]).replace("- [ ] Same task","Same task");i=start(raw,token);rows=[j for j,line in enumerate(raw.splitlines())if line.startswith("- [ ]")]
    with host(binary,run,raw,size=(690,900),scale=1.5)as(ui,p,st):
        c("mode",ui,"live",visible);picture(ui,run,i,PALETTE_A,"rapid-before",2)
        for r in rows:actual(ui,f"live-task-{r}")
        form(ui,i);field_write(ui,"destination","assets/b.svg");ui.tap("format-insert-submit")
        # Inspect consecutive first presented frames without awaiting idle.
        # Either row control is withheld until exact layout, or its actual
        # rect cannot overlap the image host. No clickable stale duplicate.
        samples=[]
        for _ in range(12):
            nodes=ui.tree();pic=next((n for n in nodes if n.get("key")==f"live-image-{i}"and n.get("opacity",1)>.5),None)
            tasks=[n for n in nodes if n.get("key")in{f"live-task-{r}"for r in rows}and n.get("opacity",1)>.5]
            if pic:
                _,y,_,h=pic["rect"];bottom=y+h
                for n in tasks:assert n["rect"][1]>=bottom-2,(pic,n)
                samples.append(dict(image_bottom=bottom,task_y=[n["rect"][1]for n in tasks]))
        assert samples
        closed(ui);want=raw.replace("assets/a.png","assets/b.svg");save(ui,p,want);picture(ui,run,i,PALETTE_B,"rapid-loaded",4/3)
        q=actual(ui,f"live-task-{rows[1]}");x,y,w,h=q["rect"];evt(ui,type="tap",x=x+w/2,y=y+h/2)
        at=want.rfind("- [ ] Same task");checked=want[:at]+want[at:].replace("- [ ] Same task","- [x] Same task",1);save(ui,p,checked)
        key(ui,"z",cmd=True);save(ui,p,want);key(ui,"z",cmd=True);save(ui,p,raw)
        picture(ui,run,i,PALETTE_A,"rapid-undo",2)
        return dict(first_presented_frames=samples,duplicate_task_after_reflow=True,exact_source_undo=True)

def main():
    a=argparse.ArgumentParser();a.add_argument("binary",type=Path);a.add_argument("output",type=Path);a.add_argument("--helper-dir","--helpers",dest="helpers",type=Path,default=Path(__file__).parent)
    a.add_argument("--baseline",action="store_true");a.add_argument("--expected-version");a.add_argument("--case",action="append")
    args=a.parse_args();global HELPERS;HELPERS=args.helpers.resolve();bind(HELPERS);args.output.mkdir()
    plan={"png":lambda b,r:baseline(b,r,"png"),"svg":lambda b,r:baseline(b,r,"svg")}if args.baseline else{
        "I01-duplicate-edit-reopen":duplicate_edit,"I02-image-only-eof":image_only_eof,"I03-unavailable-invalid-noop":unavailable_noop,
        "I04-toolbar-insertion":insert_toolbar,"I05-ime-draft":compose,"I06-external-stale":stale_external,
        "I07-protected-clipboard":protected_clipboard,"I08-narrow-dark-adjacent-grid-task":dense_narrow,
        "I09-source-escape":source_escape,"I10-unsupported-mixed":unsupported_mixed,
        "I11-hidden-source-escape":hidden_source_escape,"I12-multiple-document-path":multi_document,"I13-symlink-fence":lexical_fence,
        "I14-long-scroll":long_scroll,"I15-rapid-image-reflow":rapid_reflow}
    chosen=args.case or list(plan);cases={};failures={}
    for which in chosen:
        try:cases[which]=plan[which](args.binary.resolve(),args.output/which);print(which,"BASELINE RED reproduced"if args.baseline else"PASS",flush=True)
        except Exception as error:failures[which]=repr(error);traceback.print_exc()
    logs=list(args.output.rglob("nomder-app.log"))
    if args.expected_version:
        if not logs or not all(args.expected_version in l.read_text(errors="ignore")for l in logs):failures["build_version"]="actual startup build version mismatch"
    result=dict(binary_sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest(),baseline_complete=args.baseline and len(cases)==len(plan)and not failures,
        complete_acceptance=not args.baseline and len(cases)==len(plan)and not failures,cases=cases,failures=failures)
    (args.output/"result.json").write_text(json.dumps(result,indent=2)+"\n")
    if failures:raise SystemExit(1)
if __name__=="__main__":main()
