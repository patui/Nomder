#!/usr/bin/env python3
"""W2a product gates, actual native Nomder tooling binary and synthetic files.

The caller supplies the exact candidate binary and a new output directory.
Fixtures and helper overrides are optional. Native W1 must fail
positive W2a rendering gates; a raw fallback, refusal or parser/unit result is
NOT accepted as the requested W2a interaction.
"""
import argparse
from collections import Counter
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import runpy
import time

from PIL import Image

BOM = b"\xef\xbb\xbf"
SCREEN = (1120, 860)
HELP = {}
FIXTURES = {}
# Exact W2a authored visible body contracts, excluding decoration glyphs.
# The original source spelling stays only in the canonical document. CRLF is
# exact on disk; inspector text may normalize EOL, so selection offsets are
# always calculated from the *observed* native input text rather than guessing.
VIEWS = {
    "A01": ("Before\r\n中文样例\r\n\r\nAfter\r\n", "Before\r\n测试样例\r\n\r\nAfter\r\n"),
    "A02": ("Alpha中文Beta\r\nTail\r\n", "Alpha中文\r\nBeta\r\nTail\r\n"),
    "A03": ("First\r\n中文", "First\r\n中文\r\n"),
    "A04": ("已完成\n待处理\n\nTail\n", "已完成\n待处理\n\nTail\n"),
    "A05": ("Parent\r\nChild", "Parent\r\nChild\r\n"),
    "A06": ("Parent\r\nLeaf\r\n", "Parent\r\nLeaf\r\n\r\n"),
    "A07": ("Before\r\n中文\r\n\r\nTail\r\n", "Before\r\n中好文\r\n\r\nTail\r\n"),
    "A08": ("Before 中文 after\r\n\r\nTail", "Before 中字文 after\r\n\r\nTail"),
    "A09": (
        "原文\r\n\r\n- [x] literal\r\n> [link](./a.md)\r\n\r\n<b>raw</b>\r\n\r\n\\- escaped\r\n\r\nTail",
        "原生文\r\n\r\n- [x] literal\r\n> [link](./a.md)\r\n\r\n<b>raw</b>\r\n\r\n\\- escaped\r\n\r\nTail",
    ),
    "A10": ("First\r\n\r\nLast\r\n", "First\r\n\r\n\r\n\r\nLast\r\n"),
    "A11": ("中文\r\n", "新中文\r\n"),
}


def bind(helper_dir):
    # Use the checkout's accepted W1 helper aliases, not another branch's binary
    # or mutable test state. Those helpers need their globals initialized as in
    # their own main(); runpy objects do not share the calling script globals.
    global HELP, Inspector, node, until, key, screenshot
    HELP = runpy.run_path(str(helper_dir / "verify-live-edit.py"))
    native = runpy.run_path(str(helper_dir / "verify-format-toolbar.py"))
    Inspector, node, until, key, screenshot = [native[n] for n in ("Inspector","node","until","key","screenshot")]
    for name, fn in HELP.items():
        if callable(fn) and hasattr(fn,"__globals__") and fn.__globals__.get("__name__") == "<run_path>":
            fn.__globals__.update(dict(Inspector=Inspector,node=node,until=until,key=key,screenshot=screenshot))


def field(ui):
    return HELP["field"](ui)


def display(ui, expected):
    return HELP["display"](ui, expected)


def selected(ui, expected):
    return HELP["selected"](ui, expected)


def mode(ui, name, expected=None):
    return HELP["mode"](ui,name,expected)


def event(ui, **kw):
    return HELP["event"](ui, **kw)


def idle(ui):
    return HELP["idle"](ui)


def stamp(path):
    return HELP["file_stamp"](path)


def expected_bytes(case, raw):
    return (BOM if case["bom"] else b"") + raw.encode()


def exact(path, case, raw):
    actual = path.read_bytes()
    assert actual == expected_bytes(case, raw), (path.name, repr(actual), repr(expected_bytes(case,raw)))


def save(ui, path, case, raw):
    key(ui,"s",cmd=True)
    until(lambda: path.read_bytes() == expected_bytes(case,raw),
          f"{case['id']}: Save produced wrong canonical bytes", seconds=12)


def no_pending(ui):
    assert not node(ui,"live-pending"), "ordinary supported edit was refused"


def no_raw(ui):
    # A W1 raw Markdown edit may produce correct bytes yet still fail W2a.
    assert not node(ui,"live-source-hint"), "supported W2a syntax remained a raw source block"


def no_write(path, case, raw, original_stamp):
    exact(path,case,raw)
    assert stamp(path) == original_stamp, ("unexpected disk write",path.name,original_stamp,stamp(path))


def visible_offset(ui, needle, inside=0, occurrence=0):
    text=field(ui)["text"]
    matches=[]
    start=0
    while (i:=text.find(needle,start)) >= 0:
        matches.append(i)
        start=i+len(needle)
    assert occurrence < len(matches), (needle,text)
    idx=matches[occurrence] + inside
    assert 0 <= inside <= len(needle)
    return len(text[:idx].encode())


def eof(ui):
    return len(field(ui)["text"].encode())


def walk(ui, target):
    """Only native user navigation; assert exact visible UTF-8 endpoint."""
    assert 0 <= target <= eof(ui)
    ui.tap("input")
    key(ui,"Home",cmd=True)
    selected(ui,[0,0])
    prev=0
    for _ in range(target+1):
        if prev==target:
            return selected(ui,[target,target])
        key(ui,"Right")
        s=field(ui).get("selection")
        assert s and s[0]==s[1] and prev<s[0]<=target, (target,prev,s,field(ui)["text"])
        prev=s[0]
    raise AssertionError(("native caret unreachable",target,prev))


def caret_at(ui, target):
    walk(ui,target)
    c=until(lambda: field(ui).get("caret"),"actual native caret geometry absent")
    assert len(c)==4 and c[3]>0,c
    return c


def click_boundary(ui,target):
    """Native pointer check using a real layout caret coordinate, not byte injection."""
    x,y,w,h=caret_at(ui,target)
    px,py=x+w*.25,y+h*.5
    # Pointer events may hit either adjacent glyph at a subpixel boundary;
    # allow +/- one half-point around the *measured* position, never a model
    # assignment or broader semantic range.
    for dx in (0.,-.5,.5):
        event(ui,type="tap",x=px+dx,y=py)
        if field(ui).get("selection")==[target,target]:
            return [px+dx,py]
        time.sleep(.54)
    raise AssertionError(("native pointer did not hit exact caret",target,field(ui).get("selection"),[px,py]))


def directional(ui,start,end,*,pointer=True):
    if pointer:
        click_boundary(ui,start)
    else:
        walk(ui,start)
    direction="Right" if end>=start else "Left"
    prev=start
    for _ in range(abs(end-start)+1):
        if prev==end:
            return selected(ui,[start,end])
        key(ui,direction,shift=True)
        s=field(ui).get("selection")
        assert s and s[0]==start,s
        if direction=="Right":
            assert prev<s[1]<=end,(prev,end,s)
        else:
            assert end<=s[1]<prev,(prev,end,s)
        prev=s[1]
    raise AssertionError(("directed native selection failed",start,end,prev))


def actual_point(ui,start,end):
    """Mid-glyph actual layout point, including CJK and source fallback."""
    a=caret_at(ui,start)
    b=caret_at(ui,end)
    assert abs(a[1]-b[1]) < max(a[3],b[3])/2 and b[0]>a[0],(a,b)
    return [(a[0]+b[0])/2, (a[1]+a[3]/2+b[1]+b[3]/2)/2]


def image_rect(ui, run, name, rect):
    """Crop REAL frame via window coordinates; not a synthesized diagram."""
    full=run/f"{name}-window.png"
    screenshot(ui,full)
    with Image.open(full) as im:
        rgba=im.convert("RGB")
        sx,sy=rgba.width/ui.size[0],rgba.height/ui.size[1]
        assert abs(sx-sy)<.03, (rgba.size,ui.size)
        x,y,w,h=rect
        box=(max(0,round(x*sx)),max(0,round(y*sy)),
             min(rgba.width,round((x+w)*sx)),min(rgba.height,round((y+h)*sy)))
        assert box[0]<box[2] and box[1]<box[3],(rect,box)
        crop=rgba.crop(box)
        p=run/f"{name}-crop.png";crop.save(p)
        return crop.copy(),p


def contrast_points(image,threshold=55):
    rgb=image.convert("RGB")
    bg=Counter(rgb.getdata()).most_common(1)[0][0]
    points=[]
    for y in range(rgb.height):
        for x in range(rgb.width):
            if max(abs(v-b) for v,b in zip(rgb.getpixel((x,y)),bg))>=threshold:
                points.append((x,y))
    return bg,points


def adornment(ui,run,name,body_start,kind,plain_start=None):
    """Use actual row's measured native caret + viewport bounds to sample left gutter.

    Bullet needs nontrivial glyph ink; quote needs a vertically extended thin
    stroke. This is a bounded raster test, not a claim that labels are exact
    strings; ordered numbers additionally require exact semantic label nodes.
    """
    x,y,w,h=caret_at(ui,body_start)
    v=until(lambda: node(ui,"live-viewport"),"live viewport missing")["rect"]
    left=max(v[0]+2,x-40)
    right=x-2
    assert right-left>=3,(name,"no adornment gutter",v,[x,y,w,h])
    image,p=image_rect(ui,run,name,[left,y,right-left,h])
    bg,points=contrast_points(image)
    assert len(points)>=5,(name,"no actual adornment pixels",str(p))
    xs,ys=zip(*points)
    span=[max(xs)-min(xs)+1,max(ys)-min(ys)+1]
    if kind=="quote":
        # At least one thin, mostly contiguous column. Don't mistake a single
        # horizontal separator or caret at the *body* for the quote rule.
        counts=Counter(a for a,b in points)
        assert max(counts.values())>=max(5,int(image.height*.52)),("quote rule absent",span,str(p))
    else:
        assert span[0]>=2 and span[1]>=2,("bullet adornment lacks ink area",str(p))
    plain_pixels=None
    if plain_start is not None:
        # Compare the identical screen x interval on a verified *blank* ordinary
        # row. On a nonblank ordinary row an unindented word (e.g. “After”)
        # occupies that same interval and is not a valid negative control.
        raw=field(ui)["text"].encode()
        before=raw[:plain_start]
        assert before.endswith(b"\n"), ("ordinary comparison is not at row start",plain_start)
        prior=before[:-1].removesuffix(b"\r")
        blank=prior.rfind(b"\n")+1
        assert not prior[blank:], ("no adjacent blank row for ink control",prior[blank:])
        ordinary=caret_at(ui,blank)
        walk(ui,plain_start)  # caret itself must not contribute ink in the control crop
        ctrl,q=image_rect(ui,run,name+"-plain-control",[left,ordinary[1],right-left,ordinary[3]])
        _,plain_points=contrast_points(ctrl)
        plain_pixels=len(plain_points)
        assert len(points)>plain_pixels+4, ("adornment indistinguishable from ordinary row gutter",str(p),str(q),len(points),plain_pixels)
    return dict(crop=p.name,span=span,pixels=len(points),plain_pixels=plain_pixels,body_caret=[x,y,w,h])


def link_ink(ui,run,label):
    # Link span must actually exhibit distinguishable chromatic pixels.
    # Source-independent comparison with ordinary prose before the label.
    def bounds(needle):
        at=visible_offset(ui,needle)
        a=caret_at(ui,at);b=caret_at(ui,at+len(needle.encode()))
        assert abs(a[1]-b[1])<2 and b[0]>a[0],(a,b)
        return [a[0]+1,a[1],b[0]-a[0]-2,a[3]]
    label_rect=bounds(label)
    plain_rect=bounds("Before")
    # Move caret to another line so it can't count as link ink.
    walk(ui,eof(ui))
    link_img,p=image_rect(ui,run,"link-label-actual",label_rect)
    normal_img,q=image_rect(ui,run,"ordinary-label-actual",plain_rect)
    def chromatic(im):
        return sum(max(p)-min(p)>=30 and min(p)<=200 for p in im.getdata())
    lc,nc=chromatic(link_img),chromatic(normal_img)
    assert lc>=5 and lc>nc,("link label not actually color-styled",lc,nc,str(p))
    return dict(label_crop=p.name,normal_crop=q.name,link_chroma=lc,plain_chroma=nc)


def semantic_nodes(ui,prefix,role=None):
    """Selectors expose actual rendered controls, not projected TextEdit bytes."""
    v=until(lambda: node(ui,"live-viewport"),"live viewport absent")["rect"]
    vx,vy,vw,vh=v
    rows=[]
    for n in ui.tree():
        if n.get("opacity",1)<=.5 or not (n.get("key") or "").startswith(prefix):
            continue
        if role is not None and n.get("role")!=role:
            continue
        x,y,w,h=n["rect"]
        if w>0 and h>0 and vx<=x<vx+vw and vy<=y<vy+vh:
            rows.append(n)
    return sorted(rows,key=lambda n:(n["rect"][1],n["rect"][0]))


def tasks(ui,n):
    # Native roles + stable prefix; no accepting raw "[x]" text as a checkbox.
    rows=semantic_nodes(ui,"live-task-",role="checkbox")
    assert len(rows)==n,("expected actual semantic task checkboxes",n,rows)
    return rows


def task_press(ui,run,name,index,total):
    checkbox=tasks(ui,total)[index]
    r=checkbox["rect"]
    im,p=image_rect(ui,run,name,r)
    _,pts=contrast_points(im)
    assert len(pts)>=4,("actual checkbox crop is blank",str(p))
    x,y,w,h=r
    event(ui,type="tap",x=x+w/2,y=y+h/2)
    return dict(key=checkbox["key"],rect=r,pixel_crop=p.name,ink=len(pts))


def ordinal_nodes(ui,run,expected,stage):
    markers=semantic_nodes(ui,"live-list-marker-")
    labels=[]
    for i,n in enumerate(markers):
        text=str(n.get("text") or n.get("label") or "").strip()
        label=text.rstrip(".)")
        assert label.isdigit(),("ordered marker semantic text not an ordinal",n)
        im,p=image_rect(ui,run,f"{stage}-{i}",n["rect"])
        _,pts=contrast_points(im)
        assert len(pts)>=4,("ordered marker not painted",str(p))
        labels.append(int(label))
    assert labels==expected,("ordered marker changed numbering",labels,expected)
    return labels


def tabs(ui):
    return {n["key"]:n.get("label") for n in ui.tree()
            if (n.get("key") or "").startswith("select-") and n.get("role")=="tab"}


@contextmanager
def host(binary,run,case,*,autosave=False,extra=()):
    run.mkdir(parents=True)
    path=run/"Actual.md"
    original=case["source"]; expected=case["expected_source"]
    path.write_bytes(expected_bytes(case,original))
    state=stamp(path)
    assert hashlib.sha256(path.read_bytes()).hexdigest()==case["sha256"]["before.md"]
    assert hashlib.sha256(expected_bytes(case,expected)).hexdigest()==case["sha256"]["expected.md"]
    with Inspector(binary,run/"host",[path,*extra],watching=False,autosave=autosave,
                   size=SCREEN,duration=180,scale=1,theme="light") as ui:
        ui.rpc("hello",timeout=45)
        if extra:
            tab=until(lambda:next((k for k,v in tabs(ui).items() if "Actual.md" in str(v)),None),"Actual.md tab absent")
            ui.tap(tab)
        mode(ui,"live",VIEWS[case["id"]][0])
        idle(ui)
        no_write(path,case,original,state)
        if case["id"]!="A09":
            no_raw(ui)
        screenshot(ui,run/"actual-live-before.png")
        yield ui,path,state


def accepted(ui,path,c,after):
    display(ui,after)
    no_pending(ui)
    save(ui,path,c,c["expected_source"])
    exact(path,c,c["expected_source"])


def undo_redo(ui,path,c,*,expected_before=None,expected_after=None):
    before,after=VIEWS[c["id"]]
    key(ui,"z",cmd=True)
    display(ui,before);no_pending(ui)
    if expected_before is not None:
        selected(ui,expected_before)
    save(ui,path,c,c["source"])
    key(ui,"z",cmd=True,shift=True)
    display(ui,after);no_pending(ui)
    if expected_after is not None:
        selected(ui,expected_after)
    save(ui,path,c,c["expected_source"])


def a01(binary,root,c):
    res={}
    for reverse in (True,False):
        run=root/("reverse" if reverse else "forward")
        with host(binary,run,c) as (ui,p,st):
            left=visible_offset(ui,"中文样例")
            right=visible_offset(ui,"中文样例",2)
            evidence=adornment(ui,run,"list-body-bullet",left,"bullet",visible_offset(ui,"After"))
            start,end=(right,left) if reverse else (left,right)
            directional(ui,start,end)
            no_write(p,c,c["source"],st)
            event(ui,type="paste",text="测试")
            accepted(ui,p,c,VIEWS["A01"][1])
            caret=visible_offset(ui,"测试样例",2)
            selected(ui,[caret,caret])
            undo_redo(ui,p,c,expected_before=[start,end],expected_after=[caret,caret])
            mode(ui,"editor",c["expected_source"])
            exact(p,c,c["expected_source"])
            res["reverse" if reverse else "forward"]=dict(before_selection=[start,end],after_selection=[caret,caret],adornment=evidence)
    return res


def a02(binary,root,c):
    with host(binary,root,c) as (ui,p,st):
        at=visible_offset(ui,"Alpha中文Beta",len("Alpha中文"))
        bullet=adornment(ui,root,"before-bullet",visible_offset(ui,"Alpha"),"bullet")
        click_boundary(ui,at);key(ui,"Enter")
        accepted(ui,p,c,VIEWS["A02"][1])
        caret=visible_offset(ui,"Beta")
        selected(ui,[caret,caret])
        new=adornment(ui,root,"new-bullet",caret,"bullet")
        # Reposition native caret did not alter source; Undo retains previous caret.
        undo_redo(ui,p,c,expected_before=[at,at],expected_after=[caret,caret])
    return dict(bullet=bullet,new_bullet=new,split_endpoint=caret)


def a03(binary,root,c):
    with host(binary,root,c) as (ui,p,st):
        original_ord=ordinal_nodes(ui,root,[9,10],"original")
        at=eof(ui);click_boundary(ui,at);key(ui,"Enter")
        accepted(ui,p,c,VIEWS["A03"][1])
        caret=eof(ui);selected(ui,[caret,caret])
        next_ord=ordinal_nodes(ui,root,[9,10,11],"after")
        undo_redo(ui,p,c,expected_before=[at,at],expected_after=[caret,caret])
    return dict(original=original_ord,after=next_ord,empty_body_caret=caret)


def a04(binary,root,c):
    with host(binary,root,c) as (ui,p,st):
        rows=tasks(ui,2)
        # Body press and near-miss outside the glyph bounds must not toggle.
        body=actual_point(ui,visible_offset(ui,"待处理"),visible_offset(ui,"待处理",1))
        event(ui,type="tap",x=body[0],y=body[1]);idle(ui)
        save(ui,p,c,c["source"]);no_write(p,c,c["source"],st)
        x,y,w,h=rows[1]["rect"]
        # Near-miss just beyond strict checkbox bounds. Native closest-glyph
        # hit must not activate the adjacent control.
        event(ui,type="tap",x=x+w+1.5,y=y+h*.5);idle(ui)
        save(ui,p,c,c["source"]);no_write(p,c,c["source"],st)
        # Blank area to the right, beyond the second box and body, is a strict
        # no-op. A nearest-text-offset hit must not count as checkbox activation.
        view=node(ui,"live-viewport")["rect"]
        bx=view[0]+view[2]-18
        assert bx>x+w+20
        event(ui,type="tap",x=bx,y=y+h*.5);idle(ui)
        save(ui,p,c,c["source"]);no_write(p,c,c["source"],st)
        witness=task_press(ui,root,"unchecked-real-box",1,2)
        accepted(ui,p,c,VIEWS["A04"][1])
        # Move away so hover/pressed styling isn't counted as the state change.
        event(ui,type="move",x=bx,y=y+h*.5);idle(ui)
        checked=tasks(ui,2)[1]
        with Image.open(root/witness["pixel_crop"]) as old_image:
            old=old_image.convert("RGB")
        new,path=image_rect(ui,root,"checked-real-box",checked["rect"])
        assert old.size!=new.size or old.tobytes()!=new.tobytes(), "checkbox state changed in file, not actual pixels"
        undo_redo(ui,p,c)
        # Toggle it off via the same real hit region. First uppercase X must
        # remain exactly as authored, not globally normalized.
        task_press(ui,root,"checked-click-again",1,2)
        display(ui,VIEWS["A04"][0]);save(ui,p,c,c["source"])
        # Tab in a focused list editor now edits a certified subtree, so
        # Shift+F6 is the documented native keyboard entrance to the mounted
        # task controls. Actual Tab/Shift+Tab must traverse the checkboxes, not
        # act on the retained canonical editor selection.
        at=visible_offset(ui,"待处理",1)
        click_boundary(ui,at);selected(ui,[at,at])
        assert field(ui).get("focused"),"field did not actually own focus"
        assert "Shift+F6" in (field(ui).get("label") or ""),"task keyboard entry not discoverable in accessible field label"
        before_focus=stamp(p)
        key(ui,"F6",shift=True)
        until(lambda:(node(ui,"live-task-0") or {}).get("focused"),"keyboard route did not focus first real task")
        inaccessible=field(ui)
        assert not inaccessible.get("focused") and inaccessible.get("selection") in (None,[at,at]),inaccessible
        key(ui,"Tab")
        until(lambda:(node(ui,"live-task-1") or {}).get("focused"),"second native checkbox was not keyboard reachable")
        key(ui,"Tab",shift=True)
        until(lambda:(node(ui,"live-task-0") or {}).get("focused"),"reverse task focus traversal failed")
        key(ui,"Tab")
        until(lambda:(node(ui,"live-task-1") or {}).get("focused"),"forward task focus traversal failed")
        screenshot(ui,root/"real-keyboard-checkbox-focus.png")
        key(ui,"Delete")
        display(ui,VIEWS["A04"][0]);no_pending(ui)
        assert field(ui).get("selection") in (None,[at,at]),field(ui)
        save(ui,p,c,c["source"]);no_write(p,c,c["source"],before_focus)
        until(lambda:(node(ui,"live-task-1") or {}).get("focused"),"checkbox lost focus after non-editing Delete")
        # Inspector exposes selection only while the input has focus. The
        # explicit return to the native field must reveal the retained caret;
        # this is the actual selection proof, rather than guessing from None.
        key(ui,"F6",shift=True)
        until(lambda:field(ui).get("focused"),"keyboard return from checkbox failed")
        selected(ui,[at,at]);screenshot(ui,root/"retained-editor-caret.png")
        key(ui,"F6",shift=True)
        until(lambda:(node(ui,"live-task-0") or {}).get("focused"),"keyboard re-entry failed")
        key(ui,"Tab")
        until(lambda:(node(ui,"live-task-1") or {}).get("focused"),"checkbox focus re-entry failed")
        key(ui," ")
        accepted(ui,p,c,VIEWS["A04"][1])
        until(lambda:(node(ui,"live-task-1") or {}).get("focused"),"task lost keyboard focus after activation")
        key(ui," ");save(ui,p,c,c["source"])
        until(lambda:(node(ui,"live-task-1") or {}).get("focused"),"task lost keyboard focus after second Space")
        key(ui,"z",cmd=True);save(ui,p,c,c["expected_source"])
        # Canonical Undo itself returns to the field. Re-enter the real task
        # controls and prove the explicit reverse focus route separately.
        until(lambda:field(ui).get("focused"),"canonical Undo lost editor focus")
        selected(ui,[at,at])
        key(ui,"F6",shift=True)
        until(lambda:(node(ui,"live-task-0") or {}).get("focused"),"task entry after Undo failed")
        key(ui,"Tab")
        until(lambda:(node(ui,"live-task-1") or {}).get("focused"),"task Tab after Undo failed")
        key(ui,"F6",shift=True)
        until(lambda:field(ui).get("focused"),"keyboard route did not return to native editor")
        selected(ui,[at,at])
    return dict(strict_hit=witness,body_click=body,outside_click=[bx,y+h*.5],
                check_pixels=path.name,keyboard_activation="field Shift+F6, real Tab/Shift+Tab, Delete no-op, Space, Shift+F6 back",
                actual_unfocused_input_selection=inaccessible.get("selection"),retained_caret_after_return=at)



def a05(binary,root,c):
    with host(binary,root,c) as (ui,p,st):
        tasks(ui,1)
        at=eof(ui);click_boundary(ui,at);key(ui,"Enter")
        accepted(ui,p,c,VIEWS["A05"][1])
        caret=eof(ui);selected(ui,[caret,caret])
        boxes=tasks(ui,2)
        assert abs(boxes[0]["rect"][0]-boxes[1]["rect"][0])<=2,("nested task indentation moved",boxes)
        screenshot(ui,root/"nested-unchecked-new-item.png")
        undo_redo(ui,p,c,expected_before=[at,at],expected_after=[caret,caret])
    return dict(nested_depth_preserved=True,new_task_unchecked=True,empty_caret=caret)


def a06(binary,root,c):
    with host(binary,root,c) as (ui,p,st):
        at=eof(ui)
        bullet=adornment(ui,root,"existing-empty-nested-item",at,"bullet")
        click_boundary(ui,at);key(ui,"Enter")
        accepted(ui,p,c,VIEWS["A06"][1])
        # #96: removing the marker alone left typed text as an uneditable
        # CommonMark lazy continuation. The minimum extra CRLF is now the
        # true paragraph slot. Preserve both the former exact marker removal
        # proof and the new actual typing/Undo acceptance.
        caret=eof(ui);selected(ui,[caret,caret])
        undo_redo(ui,p,c,expected_before=[at,at],expected_after=[caret,caret])
        event(ui,type="type",text="X");display(ui,VIEWS["A06"][1]+"X");no_pending(ui)
        wanted=c["expected_source"]+"X";save(ui,p,c,wanted);selected(ui,[caret+1,caret+1])
        key(ui,"z",cmd=True);display(ui,VIEWS["A06"][1]);selected(ui,[caret,caret]);save(ui,p,c,c["expected_source"])
        key(ui,"z",cmd=True,shift=True);display(ui,VIEWS["A06"][1]+"X");save(ui,p,c,wanted)
        key(ui,"z",cmd=True);display(ui,VIEWS["A06"][1]);save(ui,p,c,c["expected_source"])
    return dict(empty_marker_before=bullet,exact_removed_bytes=True,usable_independent_blank_paragraph=True)


def clipboard_body(ui,run,c,needle):
    # A real source tab acts as the clipboard consumer; use normal Ctrl+C/Ctrl+V,
    # not a synthetic "paste" event carrying the expected text.
    current=tabs(ui)
    source=next((k for k,v in current.items() if "Actual.md" in str(v)),None)
    destination=next((k for k,v in current.items() if "Clipboard.md" in str(v)),None)
    assert source and destination,current
    at=visible_offset(ui,needle);end=at+len(needle.encode())
    directional(ui,at,end,pointer=False)
    key(ui,"c",cmd=True)
    ui.tap(destination);mode(ui,"editor","target:")
    ui.tap("input");key(ui,"End",cmd=True);key(ui,"v",cmd=True)
    display(ui,"target:"+needle)
    key(ui,"s",cmd=True)
    sink=run.parent/"Clipboard.md"
    until(lambda:sink.read_bytes()==("target:"+needle).encode(),"native clipboard contained decorations or source tokens")
    ui.tap(source);mode(ui,"live",VIEWS[c["id"]][0])
    return needle


def a07(binary,root,c):
    # Isolated clipboard sink. Folder creation is test state, no user files.
    root.mkdir();dest=root/"Clipboard.md";dest.write_bytes(b"target:")
    with host(binary,root/"native",c,extra=[dest]) as (ui,p,st):
        at=visible_offset(ui,"中文")
        quote=adornment(ui,root/"native","quote-rule",at,"quote",visible_offset(ui,"Tail"))
        copied=clipboard_body(ui,root/"native",c,"中文")
        no_write(p,c,c["source"],st)
        at=visible_offset(ui,"中文",1);click_boundary(ui,at)
        event(ui,type="ime",preedit="好",cursor=[3,3])
        display(ui,VIEWS["A07"][1]);no_write(p,c,c["source"],st)
        event(ui,type="ime",commit="好")
        accepted(ui,p,c,VIEWS["A07"][1])
        selected(ui,[at+3,at+3]);undo_redo(ui,p,c)
    return dict(quote_rule=quote,clipboard=copied,source_prefixes_preserved=True)



def history_no_versions(ui,run):
    original=tabs(ui)
    tab=next((k for k,v in original.items() if "Actual.md" in str(v)),None)
    assert tab, original
    event(ui,type="tap",button="secondary",key=tab)
    until(lambda:node(ui,"tab-local-history"),"local history context action missing")
    ui.tap("tab-local-history")
    until(lambda:node(ui,"history-sidebar"),"history panel not open")
    until(lambda:any(n.get("text")=="No matching versions" for n in ui.tree()),
          "canceled preedit produced a visible history entry or failed history query")
    assert not any((n.get("key") or "").startswith("history-item-") for n in ui.tree())
    screenshot(ui,run/"history-after-cancel.png")
    ui.tap("history-back")
    until(lambda:node(ui,"input") and not node(ui,"history-sidebar"),"did not return to editor after history inspection")


def a08(binary,root,c):
    # Accidental navigation is objectively observable: the local link target is
    # available and contains a different document. No network is needed.
    root.mkdir();actual=root/"native";docs=actual/"docs"
    # host creates native directory, so stage linked target in a sibling and copy
    # its synthetic contents into correct relative path after boot but before click.
    with host(binary,actual,c,autosave=False) as (ui,p,st):
        docs.mkdir();(docs/"a.md").write_text("Navigation would be a bug.\n")
        link=link_ink(ui,actual,"中文")
        original_tabs=tabs(ui)
        at=visible_offset(ui,"中文",1)
        click_boundary(ui,at)
        assert tabs(ui)==original_tabs,"label edit click navigated instead of placing a caret"
        event(ui,type="ime",preedit="字",cursor=[3,3]);display(ui,VIEWS["A08"][1])
        no_write(p,c,c["source"],st)
        event(ui,type="ime",preedit="");display(ui,VIEWS["A08"][0])
        no_write(p,c,c["source"],st)
        history_no_versions(ui,actual)
        display(ui,VIEWS["A08"][0]);no_write(p,c,c["source"],st)
        # If cancellation polluted undo, exact source/mtime/no pending still
        # checked; subsequent commit must be one canonical transaction.
        click_boundary(ui,at);event(ui,type="ime",preedit="字",cursor=[3,3]);event(ui,type="ime",commit="字")
        accepted(ui,p,c,VIEWS["A08"][1]);selected(ui,[at+3,at+3])
        assert tabs(ui)==original_tabs
        undo_redo(ui,p,c)
    return dict(link_pixels=link,no_link_navigation=True,cancel_no_write=True,destination_title_unchanged=True)


def a09(binary,root,c):
    with host(binary,root,c) as (ui,p,st):
        expected=VIEWS["A09"][0]
        initial_bullet=adornment(ui,root,"actual-list-bullet",0,"bullet",visible_offset(ui,"Tail"))
        hint=until(lambda:node(ui,"live-source-hint"),"mixed raw fallback has no explicit status")
        original_tabs=tabs(ui)
        # Exact code body must still include literal task spelling, link,
        # HTML and escaped syntax. The body-only list must coexist with them.
        display(ui,expected)
        at=visible_offset(ui,"[x]",1)
        pos=actual_point(ui,at,at+1)
        event(ui,type="tap",x=pos[0],y=pos[1])
        until(lambda:node(ui,"live-code-source-open"),"native fenced literal lacks explicit Source route")
        # A fenced fake checkbox must not acquire a genuine task widget.
        assert not semantic_nodes(ui,"live-task-"), "fence text produced a task control"
        save(ui,p,c,c["source"]);no_write(p,c,c["source"],st)
        at=visible_offset(ui,"[link]",2)
        pos2=actual_point(ui,at,at+1)
        event(ui,type="tap",x=pos2[0],y=pos2[1]);idle(ui)
        assert tabs(ui)==original_tabs
        save(ui,p,c,c["source"]);no_write(p,c,c["source"],st)
        at=visible_offset(ui,"原文",1);click_boundary(ui,at)
        event(ui,type="paste",text="生")
        accepted(ui,p,c,VIEWS["A09"][1])
        assert path_suffix(p,c,"\r\n\r\n```md"),"raw source suffix changed"
        undo_redo(ui,p,c)
    return dict(supported_bullet=initial_bullet,raw_status=hint.get("label"),literal_task_pointer=pos,literal_link_pointer=pos2,all_raw_suffix_bytes_preserved=True)


def path_suffix(path,c,sep):
    marker=sep.encode()
    orig=expected_bytes(c,c["source"]);now=path.read_bytes()
    return orig[orig.index(marker):]==now[now.index(marker):]


def a10(binary,root,c):
    root.mkdir()
    positive=root/"positive"
    with host(binary,positive,c) as (ui,p,st):
        # Native caret in intervening blank paragraph; actual toolbar command.
        raw_input=field(ui)["text"]
        at=len(raw_input[:raw_input.index("\n")+1].encode())
        click_boundary(ui,at)
        b=until(lambda:node(ui,"format-rule"),"horizontal rule toolbar action missing")
        assert not b.get("disabled"),b
        ui.tap("format-rule")
        accepted(ui,p,c,VIEWS["A10"][1])
        # A positive gate must prove a real painted rule, not raw hyphens nor a
        # hidden empty line. Require a stable native visual node for the line.
        rules=semantic_nodes(ui,"live-rule-")
        assert len(rules)==1,("actual rendered thematic rule missing",rules)
        rx,ry,rw,rh=rules[0]["rect"]
        im,png=image_rect(ui,positive,"thematic-rule",[rx,ry-3,rw,rh+6])
        _,pts=contrast_points(im)
        assert len(pts)>=20 and max(x for x,y in pts)-min(x for x,y in pts)>=im.width*.5,("rule lacks horizontal painted stroke",str(png))
        undo_redo(ui,p,c)
    # Rule insertion is deliberately unsupported inside an actual native fenced
    # code block. Use fresh isolation, check command disabled or explicit
    # blocked outcome; **not** just that the rendered view contains raw fence.
    neg=root/"fenced-negative";neg.mkdir();f=neg/"Fence.md"
    raw="```text\r\nAlpha\r\n```\r\n"
    f.write_bytes(BOM+raw.encode());original_stamp=stamp(f)
    with Inspector(binary,neg/"host",[f],watching=False,autosave=False,
                   size=SCREEN,duration=120,scale=1,theme="light") as ui:
        ui.rpc("hello",timeout=45);mode(ui,"live","Alpha\r\n")
        at=visible_offset(ui,"Alpha",2);click_boundary(ui,at)
        until(lambda:node(ui,"live-code-source-open"),"native code lacks explicit Source route")
        rule=until(lambda:node(ui,"format-rule"),"rule toolbar command absent in fenced context")
        if not rule.get("disabled"):
            ui.tap("format-rule")
        display(ui,"Alpha\r\n");key(ui,"s",cmd=True);idle(ui)
        assert f.read_bytes()==BOM+raw.encode() and stamp(f)==original_stamp, "invalid rule insertion in fence wrote source"
        screenshot(ui,neg/"fenced-rule-refused.png")
    return dict(rule_crop=str(png.relative_to(root)),rule_node=rules[0]["key"],exact_source=True,fenced_invalid_rule_blocked=True)


def a11(binary,root,c):
    res={}
    for end in (False,True):
        run=root/("end" if end else "start")
        case=dict(c)
        if end:
            case["expected_source"]="- [x] 中文新\r\n"
            case["sha256"]=dict(c["sha256"],**{"expected.md":hashlib.sha256(expected_bytes(case,case["expected_source"])).hexdigest()})
        with host(binary,run,case,autosave=True) as (ui,p,st):
            tasks(ui,1)
            original=VIEWS["A11"][0]
            after="中文新\r\n" if end else VIEWS["A11"][1]
            at=visible_offset(ui,"中文",2 if end else 0)
            click_boundary(ui,at);event(ui,type="ime",preedit="新",cursor=[3,3])
            display(ui,after);time.sleep(2);no_write(p,case,case["source"],st)
            event(ui,type="ime",preedit="");display(ui,original);time.sleep(2);no_write(p,case,case["source"],st)
            click_boundary(ui,at);event(ui,type="ime",preedit="新",cursor=[3,3]);event(ui,type="ime",commit="新")
            accepted(ui,p,case,after)
            selected(ui,[at+3,at+3])
            key(ui,"z",cmd=True);display(ui,original);save(ui,p,case,case["source"])
            no_pending(ui)
            key(ui,"z",cmd=True,shift=True);display(ui,after);save(ui,p,case,case["expected_source"])
            exact(p,case,case["expected_source"])
            res["end" if end else "start"]=dict(caret=at,accepted=case["expected_source"],no_preedit_write=True)
    return res


CASES={f"A{i:02d}":fn for i,fn in enumerate((a01,a02,a03,a04,a05,a06,a07,a08,a09,a10,a11),1)}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("new_output",type=Path)
    parser.add_argument("--helper-dir",type=Path,default=Path(__file__).parent)
    parser.add_argument("--fixtures",type=Path,default=Path(__file__).with_name("live-edit-w2a-fixtures.json"))
    parser.add_argument("--case",action="append",choices=CASES)
    args=parser.parse_args()
    bind(args.helper_dir)
    fixtures={c["id"]:c for c in json.loads(args.fixtures.read_text())["cases"]}
    assert set(fixtures)==set(CASES)
    binary=args.binary.resolve(strict=True);out=args.new_output.resolve();out.mkdir(parents=True,exist_ok=False)
    result=dict(binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                cases={},failures={},complete_acceptance=False)
    names=args.case or list(CASES)
    for name in names:
        try:
            r=CASES[name](binary,out/name,fixtures[name])
            result["cases"][name]=r
        except Exception as e:
            # Keep all failures and partial evidence rather than stopping and
            # accidentally reporting the subset before the first failure as passed.
            import traceback
            result["failures"][name]=dict(error=repr(e),traceback=traceback.format_exc())
            print("FAIL",name,repr(e),flush=True)
        (out/"partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    result["complete_acceptance"]=(set(result["cases"])==set(CASES) and not result["failures"])
    (out/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
    print(json.dumps(dict(passed=len(result["cases"]),failed=len(result["failures"]),complete_acceptance=result["complete_acceptance"])))
    raise SystemExit(1 if result["failures"] else 0)


if __name__=="__main__":
    main()
