#!/usr/bin/env python3
"""Native W2a replay: narrow dark layout, duplicate tasks, resize/scroll,
and external file replacement. Runs synthetic documents in isolated state using
a Linux tooling Release binary. Requires real rendered controls, native pointer
and keyboard events, presented-frame resize, and exact source bytes on disk.
Run beside verify-live-edit.py (or pass --helper-dir)."""

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import runpy
import struct
import time

from PIL import Image

BOM = b"\xef\xbb\xbf"
NARROW = (620,720)
WIDE = (940,720)
SCALE = 1.5
HEAD = "HHHHHHHH"
TASK = ("同一标签 repeated wrapped task 内容  " * 5) + "末尾"
FILLERS = [f"Intervening ordinary paragraph {i:02d} 中文内容" for i in range(1,14)]
RAW = f"# {HEAD}\r\n\r\n### {HEAD}\r\n\r\n- [ ] {TASK}\r\n\r\n" + "\r\n\r\n".join(FILLERS) + f"\r\n\r\n+ [ ] {TASK}\r\n\r\nLast ordinary paragraph\r\n"
CHECKED = RAW.replace(f"+ [ ] {TASK}", f"+ [x] {TASK}",1)
TASK_ROWS = [i for i,line in enumerate(RAW.splitlines()) if line.startswith(("- [ ] ","+ [ ] "))]
HELP = {}


def bind(directory):
    global HELP, Inspector, node, until, key, screenshot
    HELP = runpy.run_path(str(directory / "verify-live-edit.py"))
    h = runpy.run_path(str(directory / "verify-format-toolbar.py"))
    Inspector,node,until,key,screenshot = [h[n] for n in ("Inspector","node","until","key","screenshot")]
    for f in HELP.values():
        if hasattr(f,"__globals__") and f.__globals__.get("__name__")=="<run_path>":
            f.__globals__.update(dict(Inspector=Inspector,node=node,until=until,key=key,screenshot=screenshot))


def field(ui): return HELP["field"](ui)
def display(ui,s): return HELP["display"](ui,s)
def selected(ui,s): return HELP["selected"](ui,s)
def idle(ui): return HELP["idle"](ui)
def event(ui,**kw): return HELP["event"](ui,**kw)
def mode(ui,name,text=None): return HELP["mode"](ui,name,text)
def stamp(p): return HELP["file_stamp"](p)
def exact(p,raw): return HELP["exact"](p,raw)
def save(ui,p,raw): return HELP["save"](ui,p,raw)


def task_projection(raw):
    # This fixture has intentionally simple source syntax. Exact expected visible
    # strings are derived ONLY from the fixed authored synthetic fixture,
    # never from product-generated output or by stripping arbitrary user Markdown.
    string = raw.replace(f"# {HEAD}",HEAD,1).replace(f"### {HEAD}",HEAD,1)
    for spelling in ("- [ ] ","+ [ ] ","- [X] ","+ [X] ","- [x] ","+ [x] "):
        string=string.replace("\r\n"+spelling,"\r\n")
        if string.startswith(spelling):
            string=string[len(spelling):]
    return string


def split_positions(text):
    # Synthetic ASCII and BMP CJK; CRLF is one native grapheme.
    points=[0]
    i=0;b=0
    while i<len(text):
        k=2 if text[i:i+2]=="\r\n" else 1
        b+=len(text[i:i+k].encode())
        points.append(b);i+=k
    return points


def caret_offset(ui):
    n=field(ui); s=n.get("selection")
    assert s is not None and s[0]==s[1],("expected real collapsed native selection",s)
    return s[0]


def locate(ui,needle,occurrence=0,inside=0):
    text=field(ui)["text"]; indexes=[]; i=0
    while (at:=text.find(needle,i))>=0:
        indexes.append(at);i=at+len(needle)
    assert occurrence<len(indexes),(needle,occurrence,indexes)
    assert 0<=inside<=len(needle)
    return len(text[:indexes[occurrence]+inside].encode())


def focus_input(ui):
    n=field(ui)
    if n.get("focused"):
        return
    # Large multiline editor may have a rect extending well past the viewport.
    # Click the visible intersection toward its right side (never a task mark)
    # rather than the center of an off-screen field.
    x,y,w,h=n["rect"]
    v=node(ui,"live-viewport")
    vx,vy,vw,vh=v["rect"] if v else (0,0,*ui.size)
    left=max(x,vx,0);right=min(x+w,vx+vw,ui.size[0])
    top=max(y,vy,0);bottom=min(y+h,vy+vh,ui.size[1])
    assert right-left>8 and bottom-top>8,("native input is not visibly focusable",n,v)
    event(ui,type="tap",x=right-6,y=top+(bottom-top)*.5)
    until(lambda:field(ui).get("focused"),"actual native input did not take focus")


def go(ui,target):
    """Native key navigation in batches of at most 48 visible graphemes."""
    text=field(ui)["text"]; positions=split_positions(text)
    assert target in positions,("invalid visible fixture offset",target)
    ix=positions.index(target)
    focus_input(ui)
    from_start=ix <= len(positions)-1-ix
    name="Right" if from_start else "Left"
    key(ui,"Home" if from_start else "End",cmd=True)
    current=caret_offset(ui)
    assert current in positions and ((from_start and current<=target) or (not from_start and current>=target)), (target,current)
    attempts=0
    while current!=target:
        attempts+=1
        assert attempts<=len(positions)+2,("stalled native caret walk",current,target)
        n=abs(positions.index(current)-ix)
        chunk=min(48,n)
        prev=current
        ui.rpc("input",{"events":[dict(t=i*.002,type="key",name=name) for i in range(chunk)]},timeout=30)
        current=caret_offset(ui)
        assert current in positions,("caret not UTF-8/grapheme aligned",current)
        if from_start: assert prev<current<=target,(prev,current,target)
        else: assert target<=current<prev,(prev,current,target)
    return selected(ui,[target,target])


def caret_geometry(ui,target):
    go(ui,target)
    n=selected(ui,[target,target]);c=until(lambda:field(ui).get("caret"),"native caret geometry missing")
    assert len(c)==4 and c[3]>0
    return dict(offset=target,caret=list(c),input_rect=n["rect"],relative_y=c[1]-n["rect"][1])


def tap_boundary(ui,target):
    g=caret_geometry(ui,target);x,y,w,h=g["caret"]
    for dx in (0.,-.5,.5):
        event(ui,type="tap",x=x+dx,y=y+h*.5)
        if field(ui).get("selection")==[target,target]:
            return [x+dx,y+h*.5]
        time.sleep(.54)
    raise AssertionError(("native pointer didn't hit real caret boundary",target,field(ui).get("selection"),g))


def viewport(ui):
    v=until(lambda:node(ui,"live-viewport"),"real Live viewport not mounted")
    x,y,w,h=v["rect"]
    assert w>80 and h>50,(v,ui.size)
    return v


def whole(ui,run,name):
    p=run/(name+"-window.png")
    sha=screenshot(ui,p)
    with Image.open(p) as im:
        ratio=[im.width/ui.size[0],im.height/ui.size[1]]
        assert .9<=ratio[0]<=2.1 and abs(ratio[0]-ratio[1])<.03,("actual screenshot dimensions mismatch logical window",im.size,ui.size)
        if abs(ratio[0]-SCALE)>.06:
            raise AssertionError(("not requested elevated native pixel scale",ratio,im.size,ui.size))
    return p,sha


def crop(ui,run,name,rect,*,pad=0):
    p,sha=whole(ui,run,name)
    with Image.open(p) as im:
        sx,sy=im.width/ui.size[0],im.height/ui.size[1]
        x,y,w,h=rect;box=(round((x-pad)*sx),round((y-pad)*sy),round((x+w+pad)*sx),round((y+h+pad)*sy))
        assert 0<=box[0]<box[2]<=im.width and 0<=box[1]<box[3]<=im.height,("crop not within actual window",box,im.size,rect)
        out=im.convert("RGB").crop(box)
        target=run/(name+"-actual-crop.png");out.save(target)
    return out,target,sha


def ink(image,threshold=75):
    rgb=image.convert("RGB")
    bg=Counter(rgb.getdata()).most_common(1)[0][0]
    points=[(x,y) for y in range(rgb.height) for x in range(rgb.width)
            if max(abs(a-b) for a,b in zip(rgb.getpixel((x,y)),bg))>=threshold]
    assert points,("crop has no actual contrasting ink",image.size,bg)
    xs,ys=zip(*points)
    return dict(background=bg,points=len(points),bbox=[min(xs),min(ys),max(xs)+1,max(ys)+1],
                width=max(xs)-min(xs)+1,height=max(ys)-min(ys)+1)


def marker_nodes(ui):
    v=viewport(ui)["rect"];vx,vy,vw,vh=v
    markers=[]
    for n in ui.tree():
        if n.get("opacity",1)<=.5 or not (n.get("key") or "").startswith("live-task-") or n.get("role")!="checkbox":
            continue
        x,y,w,h=n["rect"]
        if w>0 and h>0 and vx <= x < vx+vw and vy <= y < vy+vh:
            markers.append(n)
    return markers


def marker_for(ui,run,ordinal,stage):
    # First locate the exact duplicate body start using real keyboard geometry.
    # Pair marker to current row by *geometry*, not whichever key appears first.
    start=locate(ui,TASK,ordinal)
    g=caret_geometry(ui,start);cx,cy,cw,ch=g["caret"]
    v=viewport(ui)["rect"];vx,vy,vw,vh=v
    assert vy<=cy and cy+ch<=vy+vh,("body start not genuinely visible",ordinal,g,v)
    choices=[]
    for n in marker_nodes(ui):
        x,y,w,h=n["rect"]
        if abs((y+h/2)-(cy+ch/2))<max(h,ch)*.75 and x+w<=cx+3 and x>=vx:
            choices.append(n)
    assert len(choices)==1,("no unambiguous semantic checkbox for exact row",ordinal,g,choices,marker_nodes(ui))
    n=choices[0]
    assert n["key"]==f"live-task-{TASK_ROWS[ordinal]}",("wrong physical row identity",ordinal,n,TASK_ROWS)
    label=n.get("accessibleName") or n.get("label") or n.get("text")
    assert label,("checkbox lacks native accessible label",n)
    identity=dict(key=n["key"],label=label,role=n["role"],rect=n["rect"])
    x,y,w,h=identity["rect"]
    # Real checkbox should be in viewport, visible on first *visual* line only,
    # not drifting to another wrapped line or beyond scroll clip.
    assert vx<=x and x+w<=vx+vw and vy<=y and y+h<=vy+vh,(identity,v)
    event(ui,type="move",x=vx+vw-10,y=vy+8);idle(ui)
    im,p,sha=crop(ui,run,f"{stage}-task{ordinal+1}",identity["rect"],pad=1)
    f=ink(im)
    assert f["points"]>=8 and f["width"]>=3 and f["height"]>=3,("task affordance missing painted glyph",identity,f)
    identity.update(crop=p.name,frame_hash=sha,ink=f,body_offset=start,body_caret=g["caret"])
    return identity


def heading_crop(ui,run,ordinal,stage):
    at=locate(ui,HEAD,ordinal);a=caret_geometry(ui,at);b=caret_geometry(ui,at+len(HEAD))
    x,y,_,h=a["caret"];bx,by,_,bh=b["caret"]
    assert abs(by-y)<3 and bx>x,("heading wrapped/clipped unexpectedly",a,b)
    # Move caret off the measured glyph run to the immediately next blank line.
    # Re-measure input rect to make sure that pure caret motion did not scroll.
    previous=field(ui)["rect"];go(ui,at+len(HEAD)+2);now=field(ui)["rect"]
    assert abs(now[1]-previous[1])<=1,("header moved while collecting shape",previous,now)
    im,p,sha=crop(ui,run,f"{stage}-heading{ordinal+1}",[x,y,bx-x,max(h,bh)],pad=3)
    f=ink(im);f.update(crop=p.name,frame_hash=sha,caret_rects=[a["caret"],b["caret"]])
    return f


def wrap_measure(ui,ordinal):
    start=locate(ui,TASK,ordinal);end=start+len(TASK.encode())
    a,b=caret_geometry(ui,start),caret_geometry(ui,end)
    delta=b["relative_y"]-a["relative_y"]
    h=max(a["caret"][3],b["caret"][3])
    assert delta>=h*.9,("expected an actually wrapped long task line",ordinal,a,b,delta)
    return dict(start=a,end=b,vertical_distance=delta,line_height=h)


def unchanged(ui,p,raw,old_stamp,selection=None):
    exact(p,raw);assert stamp(p)==old_stamp,("view/input-navigation wrote source",old_stamp,stamp(p))
    assert not node(ui,"live-pending") and not node(ui,"external-conflict")
    if selection is not None:
        assert field(ui).get("selection")==selection,("view changed actual caret/selection",selection,field(ui).get("selection"))


def resize(ui,width,height):
    before=viewport(ui)["rect"]
    r=ui.rpc("window.resize",{"width":width,"height":height,"awaitFrame":True},timeout=25)
    assert r.get("presented") and r.get("width")==width and r.get("height")==height,("resize lacked presented-frame ACK",r)
    ui.size=(width,height)
    idle(ui);after=viewport(ui)["rect"]
    assert abs(after[2]-before[2])>=80,("real live viewport did not resize",before,after,r)
    return dict(ack=r,before=before,after=after)


def scroll_mixed(ui,run):
    v=viewport(ui)["rect"]
    # The first task is near the top; a second identical label is many ordinary
    # rows lower. Native wheel—not jumping the source model—must really move
    # text layout, while preserving selection anchor.
    x,y,w,h=v
    go(ui,locate(ui,TASK,0,4));sel=field(ui)["selection"]
    first_node=field(ui);first=first_node["rect"]
    old,_=whole(ui,run,"before-scroll")
    event(ui,type="wheel",x=x+w*.80,y=y+h*.68,dy=-1200,precise=True);idle(ui)
    after_node=field(ui);after=after_node["rect"]
    new,sha=whole(ui,run,"after-scroll")
    scroll_before=first_node.get("scrolled",[0,0])
    scroll_after=after_node.get("scrolled",[0,0])
    geometric_movement=max(abs(after[1]-first[1]),abs(scroll_after[1]-scroll_before[1]))
    assert geometric_movement>=30,("wheel failed to actually scroll retained input",first,after,scroll_before,scroll_after)
    assert field(ui).get("selection")==sel,("pure scroll moved anchor or caret",sel,field(ui).get("selection"))
    with Image.open(old) as a,Image.open(new) as b:
        assert a.tobytes()!=b.tobytes(),"scroll did not change actual pixels"
    # Return through ordinary wheel without modifying source selection.
    event(ui,type="wheel",x=x+w*.80,y=y+h*.68,dy=1200,precise=True);idle(ui)
    assert field(ui).get("selection")==sel
    return dict(before=first,after=after,scroll_before=scroll_before,scroll_after=scroll_after,preserved_selection=sel,frame_hash=sha)


def stress_geometry(binary,out):
    out.mkdir();p=out/"DuplicateTasks.md";p.write_bytes(BOM+RAW.encode());original_stamp=stamp(p)
    result={}
    with Inspector(binary,out/"host",[p],watching=False,autosave=False,
                   size=NARROW,duration=300,scale=SCALE,theme="dark") as ui:
        ui.rpc("hello",timeout=45)
        HELP["set_product_dark"](ui)
        shown=task_projection(RAW);done=task_projection(CHECKED)
        mode(ui,"live",shown)
        assert not node(ui,"live-source-hint"),"supported task/heading still raw"
        assert shown.count(TASK)==2 and field(ui)["text"].count(TASK)==2
        # Prove actual product dark rendering at elevated scale, not just a hint
        # passed to the window host.
        before,sha=whole(ui,out,"initial-dark-narrow")
        with Image.open(before) as im:
            rgb=im.convert("RGB")
            assert max(rgb.getpixel((rgb.width-26,rgb.height-60)))<100,("actual app background not dark",rgb.size)
        h1,h3=heading_crop(ui,out,0,"dark-narrow"),heading_crop(ui,out,1,"dark-narrow")
        assert h1["height"]>=h3["height"]*1.10,("mixed heading sizes not visible in actual pixels",h1,h3)
        result["heading_ink"]=[h1,h3]
        a=marker_for(ui,out,0,"initial");b=marker_for(ui,out,1,"initial")
        assert a["key"]!=b["key"],("duplicate body spellings aliased same marker",a,b)
        assert a["body_offset"]!=b["body_offset"]
        result["initial_rows"]=[a,b]
        (out/"geometry-partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
        result["narrow_wrap"]=[wrap_measure(ui,0),wrap_measure(ui,1)]
        result["scroll"]=scroll_mixed(ui,out)
        unchanged(ui,p,RAW,original_stamp)

        # Native resize preserves exact byte-domain *directional selection*, not
        # merely a collapsed source offset. Test at a wrapped duplicate row.
        offset=locate(ui,TASK,1,2);tap_boundary(ui,offset)
        key(ui,"Left",shift=True)
        reverse=[offset,locate(ui,TASK,1,1)]
        selected(ui,reverse);result["wide_resize"]=resize(ui,*WIDE)
        selected(ui,reverse);display(ui,shown);unchanged(ui,p,RAW,original_stamp,reverse)
        wide_a=marker_for(ui,out,0,"wide");wide_b=marker_for(ui,out,1,"wide")
        wide_wrap=wrap_measure(ui,1)
        assert wide_wrap["vertical_distance"]<result["narrow_wrap"][1]["vertical_distance"],("wider actual field did not reduce wrap rows",wide_wrap,result["narrow_wrap"][1])
        result["wide_rows"]=[wide_a,wide_b];result["wide_wrap"]=wide_wrap
        (out/"geometry-partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
        # Restore the original reverse selection through actual native keys and
        # ensure the second resize doesn't reset it to end-of-document.
        tap_boundary(ui,offset);key(ui,"Left",shift=True);selected(ui,reverse)
        result["narrow_resize"]=resize(ui,*NARROW)
        selected(ui,reverse);display(ui,shown);unchanged(ui,p,RAW,original_stamp,reverse)

        # Click the second duplicate through its freshly resolved *actual* marker
        # bounds after reflow/scroll. No-op body press first, then strict box center.
        current=marker_for(ui,out,1,"returned-second")
        body=locate(ui,TASK,1,3);tap_boundary(ui,body)
        save(ui,p,RAW);unchanged(ui,p,RAW,original_stamp)
        current=marker_for(ui,out,1,"before-second-toggle")
        x,y,w,h=current["rect"]
        event(ui,type="tap",x=x+w/2,y=y+h/2);display(ui,done)
        assert not node(ui,"live-pending")
        exact(p,RAW);save(ui,p,CHECKED)
        assert p.read_bytes()==BOM+CHECKED.encode()
        result["second_press"]=[x+w/2,y+h/2]
        unchanged_first=marker_for(ui,out,0,"first-after-second-toggle")
        changed_second=marker_for(ui,out,1,"second-after-toggle")
        with Image.open(out/current["crop"]) as old,Image.open(out/changed_second["crop"]) as new:
            assert old.size!=new.size or old.convert("RGB").tobytes()!=new.convert("RGB").tobytes(),"checked file state but no marker redraw"
        # Source has exact first unchecked + second checked; verify first
        # marker's real shape is stable too (allow subpixel raster offsets).
        first_ratio=unchanged_first["ink"]["points"]/a["ink"]["points"]
        assert .75<=first_ratio<=1.25,("first marker shape changed despite unchanged source row",a,unchanged_first)
        result["after_toggle"]=[unchanged_first,changed_second]
        (out/"geometry-partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
        # Same canonical undo/redo transaction, across actual mode switches.
        mode(ui,"editor",CHECKED);focus_input(ui);key(ui,"z",cmd=True);display(ui,RAW);save(ui,p,RAW)
        mode(ui,"live",shown);focus_input(ui);key(ui,"z",cmd=True,shift=True);display(ui,done);save(ui,p,CHECKED)
        mode(ui,"editor",CHECKED);focus_input(ui);key(ui,"z",cmd=True);display(ui,RAW);save(ui,p,RAW)
        mode(ui,"live",shown)
        result["final_rows"]=[marker_for(ui,out,0,"restored"),marker_for(ui,out,1,"restored")]
        exact(p,RAW)
    result["final_sha256"]=hashlib.sha256(p.read_bytes()).hexdigest()
    return result


ORIGINAL="# External original\r\n\r\n- [ ] 中文任务\r\n"
EXTERNAL="# External replacement newer\r\n\r\n- [X] 磁盘版\r\n\r\nTail from other writer\r\n"
LATEST="# Latest external writer\r\n\r\n+ [ ] 最新内容\r\n"
LOCAL=ORIGINAL.replace("中文任务","中本地文任务")
COMPOSED=ORIGINAL.replace("中文任务","中候文任务")


def external_projection(raw):
    projected=raw.replace("# External original","External original",1).replace("# External replacement newer","External replacement newer",1).replace("# Latest external writer","Latest external writer",1)
    return projected.replace("\r\n- [ ] ","\r\n").replace("\r\n- [X] ","\r\n").replace("\r\n+ [ ] ","\r\n")


def atomic_replace(p,raw):
    # Same-directory rename really changes the file inode. No editor state
    # mutation, no handcrafted watcher callback, no sleeps as sole proof.
    previous=stamp(p)
    hidden=p.with_name("atomic-external.tmp")
    with hidden.open("xb") as f:
        f.write(BOM+raw.encode());f.flush();os.fsync(f.fileno())
    os.replace(hidden,p)
    current=stamp(p)
    assert current["inode"]!=previous["inode"],("atomic rename didn't replace inode",previous,current)
    exact(p,raw)
    return current


def preserved_disk(p,raw,old):
    exact(p,raw);assert stamp(p)==old,("Nomder wrote over newer file or changed disk metadata",raw,old,stamp(p))


def conflict(ui):
    return until(lambda:node(ui,"external-conflict"),"watcher did not surface actual external conflict",seconds=15)


def no_conflict(ui):
    until(lambda:not node(ui,"external-conflict"),"external conflict did not clear",seconds=15)


def note(ui, text):
    return any(text in (n.get("text") or "") for n in ui.tree() if n.get("opacity",1)>.5)

def snapshots(run):
    # Nomder stores original Markdown byte snapshots as revision-<id>.md.
    # Compare content, not only a count (an accidental replacement is also an error).
    return {p.name:hashlib.sha256(p.read_bytes()).hexdigest()
            for p in (run/"host/state/history-v1").glob("revision-*.md")}

def detached_draft(run,raw):
    # Decode the durable journal, not a badge claiming recovery succeeded.
    found=[]
    header=b"Nomder draft v2\n"
    for path in (run/"host/state/drafts").rglob("*.draft"):
        data=path.read_bytes()
        assert data.startswith(header),path
        body=data[len(header):]
        bom,caret=struct.unpack_from("<BI",body);fields=[];pos=5
        for _ in range(4):
            (size,)=struct.unpack_from("<I",body,pos);pos+=4
            fields.append(body[pos:pos+size]);pos+=size
        assert pos==len(body),path
        original,hint,baseline,content=fields
        if content==raw.encode():
            assert (original,baseline,bom)==(b"",b"",1) and caret>0 and "Watched.md" in hint.decode(),(original,baseline,bom,caret,hint)
            found.append(path)
    assert len(found)<=1,found
    return bool(found)

def resolve_reload(ui,p,expected):
    # Explicit user-visible conflict action after verifying local preservation.
    # New external replacement during confirmation must be read, not old cached
    # text from banner creation. Only synthetic fixture may be discarded.
    conflict(ui);ui.tap("conflict-reload")
    until(lambda:node(ui,"conflict-confirm-reload"),"conflict reload confirmation did not open")
    latest_stamp=atomic_replace(p,expected)
    ui.tap("conflict-confirm-reload");no_conflict(ui)
    display(ui,external_projection(expected));preserved_disk(p,expected,latest_stamp)
    return latest_stamp


def stress_external(binary,out,phase):
    out.mkdir();p=out/"Watched.md";p.write_bytes(BOM+ORIGINAL.encode());first_stamp=stamp(p)
    # Dirty case with autosave off ensures a genuinely unsaved local revision;
    # IME cases also exercise autosave ON separately. No watcher injections.
    autosave=phase in ("ime-cancel","ime-commit")
    docs=[p]
    if phase=="ime-no-recovery":
        sink=out/"Clipboard.md";sink.write_text("sink:");docs.append(sink)
    with Inspector(binary,out/"host",docs,watching=True,autosave=autosave,
                   size=(940,720),duration=180,scale=1,theme="light") as ui:
        ui.rpc("hello",timeout=45)
        if phase=="ime-no-recovery":
            def tab(file):
                return until(lambda:next((n["key"] for n in ui.tree() if n.get("role")=="tab" and file in (n.get("label") or "")),None),"missing "+file)
            source_tab=tab(p.name);sink_tab=tab(sink.name);ui.tap(source_tab)
        mode(ui,"live",external_projection(ORIGINAL))
        before_history=snapshots(out)
        assert not node(ui,"live-source-hint");exact(p,ORIGINAL)
        if phase=="clean":
            fresh=atomic_replace(p,EXTERNAL)
            # Settled actual input must reflect newer version automatically,
            # including task body; old text and old marker mapping are stale.
            display(ui,external_projection(EXTERNAL));no_conflict(ui)
            key(ui,"s",cmd=True);idle(ui);preserved_disk(p,EXTERNAL,fresh)
            mode(ui,"editor",EXTERNAL);mode(ui,"live",external_projection(EXTERNAL))
            screenshot(ui,out/"clean-external-actual.png")
            preserved_disk(p,EXTERNAL,fresh)
            return dict(phase=phase,new_inode=fresh["inode"],auto_reproject=True,no_write=True)

        at=locate(ui,"中文任务",0,1);tap_boundary(ui,at)
        if phase=="dirty":
            event(ui,type="paste",text="本地");display(ui,external_projection(LOCAL))
            exact(p,ORIGINAL);assert stamp(p)==first_stamp
            fresh=atomic_replace(p,EXTERNAL);conflict(ui)
            display(ui,external_projection(LOCAL))
            key(ui,"s",cmd=True);idle(ui);preserved_disk(p,EXTERNAL,fresh)
            display(ui,external_projection(LOCAL));screenshot(ui,out/"dirty-conflict.png")
            # Recovery is explicitly OFF for this case. Destructive reload is
            # required to refuse if it cannot first preserve the dirty copy.
            ui.tap("conflict-reload")
            until(lambda:node(ui,"conflict-confirm-reload"),"missing explicit reload confirmation")
            latest=atomic_replace(p,LATEST);ui.tap("conflict-confirm-reload")
            until(lambda:note(ui,"Could not reload safely"),"silent refusal or unsafe reload with recovery disabled")
            display(ui,external_projection(LOCAL));conflict(ui);preserved_disk(p,LATEST,latest)
            assert snapshots(out)==before_history
            screenshot(ui,out/"dirty-reload-safely-refused.png")
            return dict(phase=phase,recovery_disabled_refusal=True,local_copy_retained=True,external_never_overwritten=True,newer_inode=latest["inode"])

        assert phase in ("ime-cancel","ime-commit","ime-no-recovery")
        event(ui,type="ime",preedit="候",cursor=[3,3])
        display(ui,external_projection(COMPOSED));exact(p,ORIGINAL);assert stamp(p)==first_stamp
        fresh=atomic_replace(p,EXTERNAL);conflict(ui)
        display(ui,external_projection(COMPOSED))
        time.sleep(2);preserved_disk(p,EXTERNAL,fresh)
        # While composition owns focus, ordinary save key must not overwrite a
        # newer file. No checking only at the end: assert on both sides of IME.
        key(ui,"s",cmd=True);idle(ui);preserved_disk(p,EXTERNAL,fresh)
        display(ui,external_projection(COMPOSED));screenshot(ui,out/"ime-conflict-preedit.png")
        assert snapshots(out)==before_history, "preedit created a false history revision"
        if phase=="ime-cancel":
            event(ui,type="ime",preedit="")
            # No earlier dirty edit: after cancellation there is no local version
            # to recover. Adopt the real newer disk content and dismiss the guard.
            display(ui,external_projection(EXTERNAL));no_conflict(ui)
            key(ui,"s",cmd=True);idle(ui);preserved_disk(p,EXTERNAL,fresh)
            assert not detached_draft(out,COMPOSED)
            assert not any(x.read_bytes().removeprefix(BOM)==COMPOSED.encode() for x in (out/"host/state/history-v1").glob("revision-*.md"))
            screenshot(ui,out/"ime-after-cancel.png")
            return dict(phase=phase,transition="adopted-newer",composition_never_written=True,newer_disk_untouched=True,final_inode=fresh["inode"])

        event(ui,type="ime",commit="候")
        if phase=="ime-no-recovery":
            # User can copy the *actual attempted text* even though the source
            # commit is refused. Use another real document as clipboard consumer.
            until(lambda:node(ui,"live-pending"),"unrecoverable composition was silently dropped")
            until(lambda:note(ui,"Local recovery is unavailable"),"missing explanation for refusal")
            conflict(ui);preserved_disk(p,EXTERNAL,fresh);assert snapshots(out)==before_history
            screenshot(ui,out/"ime-no-recovery-refused.png")
            ui.tap("live-copy-pending");ui.tap(sink_tab);mode(ui,"editor","sink:")
            ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True)
            display(ui,"sink:"+external_projection(COMPOSED));key(ui,"s",cmd=True)
            until(lambda:HELP["lf"](sink.read_text())=="sink:"+HELP["lf"](external_projection(COMPOSED)),"attempted text was not recoverable from native clipboard")
            ui.tap(source_tab);until(lambda:node(ui,"live-pending"),"switching tab discarded recovery")
            preserved_disk(p,EXTERNAL,fresh);ui.tap("live-discard")
            display(ui,external_projection(EXTERNAL));no_conflict(ui)
            preserved_disk(p,EXTERNAL,fresh)
            return dict(phase=phase,local_commit_refused=True,attempted_content_copied=True,newer_disk_untouched=True)
        # An active conflict must keep legitimate local typing in canonical
        # buffer (or explicitly retain attempted input), never write it over
        # the newer file. Require the currently specified W1/W2 behavior: one
        # local canonical commit. A refusal is a FAIL for this positive branch,
        # even if it is safe on disk.
        display(ui,external_projection(COMPOSED));conflict(ui)
        assert not node(ui,"live-pending"),"active IME commit was refused rather than retained as local edit"
        time.sleep(2);preserved_disk(p,EXTERNAL,fresh)
        key(ui,"s",cmd=True);idle(ui);preserved_disk(p,EXTERNAL,fresh)
        display(ui,external_projection(COMPOSED));conflict(ui)
        assert snapshots(out)==before_history, "conflicted local IME text was wrongly saved to document history"
        until(lambda:detached_draft(out,COMPOSED),"source-safe detached local IME draft not actually persisted")
        screenshot(ui,out/"ime-commit-retained.png")
        latest=resolve_reload(ui,p,LATEST)
        return dict(phase=phase,commit_retained_locally=True,external_never_overwritten=True,reload_latest_inode=latest["inode"])


def narrow_deep_list(binary,out):
    """#175: after #111 a 41-level nested list stays a native semantic projection
    even when the narrow viewport cannot fit the deepest indent. Width changes
    must not turn it into a raw Markdown fallback. Source bytes stay exact."""
    rows="\r\n".join(("  "*n)+"- row "+str(n) for n in range(41))
    raw="# Intro\r\n\r\n"+rows+"\r\n\r\n**Tail**\r\n"
    native="Intro\r\n\r\n"+"\r\n".join("row "+str(n) for n in range(41))+"\r\n\r\nTail\r\n"
    target=out/"narrow-indent";target.mkdir();p=target/"Limits.md"
    p.write_bytes(BOM+raw.encode());old=stamp(p)
    def markers(ui):
        return [n for n in ui.tree() if (n.get("key") or "").startswith("live-list-marker-") and n.get("opacity",1)>.5]
    widths={}
    with Inspector(binary,target/"host",[p],watching=False,autosave=True,
                   size=(520,650),duration=120,scale=1,theme="light") as ui:
        ui.rpc("hello",timeout=45);mode(ui,"live",native)
        for label,size in (("narrow-520x650",None),("wide-1120x860",(1120,860)),("narrow-again-520x650",(520,650))):
            if size:
                r=ui.rpc("window.resize",{"width":size[0],"height":size[1],"awaitFrame":True},timeout=25)
                assert r.get("presented"),("resize lacked presented-frame ACK",label,r)
                idle(ui)
            display(ui,native)
            assert not node(ui,"live-source-hint"),("deep nested list fell back to raw Markdown",label)
            assert not node(ui,"live-pending")
            found=until(lambda:markers(ui) or None,"native list markers not presented")
            screenshot(ui,target/(label+".png"))
            widths[label]=dict(viewport=viewport(ui)["rect"],visible_list_markers=len(found))
        key(ui,"s",cmd=True);idle(ui);preserved_disk(p,raw,old)
        assert not snapshots(target),"presentational layout created document history"
        mode(ui,"editor",raw);preserved_disk(p,raw,old)
        mode(ui,"live",native);assert not node(ui,"live-source-hint")
        assert not snapshots(target)
    return dict(source_sha256=hashlib.sha256(p.read_bytes()).hexdigest(),nested_levels=41,
                native_projection_across_widths=widths,raw_fallback=False)



def fallback_limits(binary,out):
    """Limits preserve *entire* source roots, without hiding their marker bytes."""
    layouts={
        # Bounded node budget, below the independent 256 KiB document ceiling.
        "row-budget": ("\r\n".join(f"- [ ] task {n:04d}" for n in range(2049)),(900,720)),
    }
    out.mkdir();proof={}
    proof["narrow-indent"]=narrow_deep_list(binary,out)
    for name,(rows,size) in layouts.items():
        target=out/name;target.mkdir();p=target/"Limits.md"
        raw="# Intro\r\n\r\n"+rows+"\r\n\r\n**Tail**\r\n"
        visible="Intro\r\n\r\n"+rows+"\r\n\r\nTail\r\n"
        p.write_bytes(BOM+raw.encode());old=stamp(p)
        with Inspector(binary,target/"host",[p],watching=False,autosave=True,
                       size=size,duration=120,scale=1,theme="light") as ui:
            ui.rpc("hello",timeout=45);mode(ui,"live",visible)
            until(lambda:node(ui,"live-source-hint"),"missing visible original Markdown cue")
            idle(ui)
            assert not marker_nodes(ui) and not node(ui,"live-pending")
            screenshot(ui,target/"full-source-fallback.png")
            key(ui,"s",cmd=True);idle(ui);preserved_disk(p,raw,old)
            assert not snapshots(target),"presentational fallback created document history"
            mode(ui,"editor",raw);preserved_disk(p,raw,old)
            assert not snapshots(target)
        proof[name]=dict(source_sha256=hashlib.sha256(p.read_bytes()).hexdigest(),verbatim_rows=rows.count("\n")+1,other_blocks_remained_formatted=True)
    return proof


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("new_output",type=Path)
    parser.add_argument("--helper-dir",type=Path,default=Path(__file__).parent)
    parser.add_argument("--case",action="append",choices=("geometry","fallback-limits","external-clean","external-dirty","external-ime-cancel","external-ime-commit","external-ime-no-recovery"))
    args=parser.parse_args()
    bind(args.helper_dir.resolve())
    binary=args.binary.resolve(strict=True);output=args.new_output.resolve();output.mkdir(parents=True,exist_ok=False)
    cases=dict(geometry=stress_geometry,**{
        f"external-{phase}":lambda b,o,phase=phase:stress_external(b,o,phase)
        for phase in ("clean","dirty","ime-cancel","ime-commit","ime-no-recovery")
    })
    cases["fallback-limits"]=fallback_limits
    names=args.case or list(cases)
    value=dict(binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
               cases={},failures={},complete_acceptance=False)
    for name in names:
        try:
            value["cases"][name]=cases[name](binary,output/name)
        except Exception as e:
            import traceback
            value["failures"][name]=dict(error=repr(e),traceback=traceback.format_exc())
            print("FAIL",name,repr(e),flush=True)
        (output/"partial.json").write_text(json.dumps(value,ensure_ascii=False,indent=2)+"\n")
    value["complete_acceptance"]=(set(value["cases"])==set(cases) and not value["failures"])
    (output/"result.json").write_text(json.dumps(value,ensure_ascii=False,indent=2)+"\n")
    print(json.dumps(dict(passed=len(value["cases"]),failed=len(value["failures"]),complete_acceptance=value["complete_acceptance"])))
    raise SystemExit(1 if value["failures"] else 0)


if __name__=="__main__":
    main()
