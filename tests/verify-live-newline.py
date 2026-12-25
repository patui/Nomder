#!/usr/bin/env python3
"""P1 #96 exact native Return/blank input replay; only authored synthetic fixtures.
Each actual key/pointer/IME/clipboard action records before/after native state,
timestamps, file hashes, screenshots and the exact expected source bytes.
"""
import argparse, contextlib, hashlib, json, runpy, traceback
from pathlib import Path
from collections import Counter
from PIL import Image

BOM=b"\xef\xbb\xbf";H={};G={}
def bind(path):
 global H,G
 G=runpy.run_path(str(path/"verify-live-math.py"));G["bind"](path);H=G["bind"].__globals__["H"]
def c(name,*a,**kw):return G["c"](name,*a,**kw)
def node(ui,k):return G["node"](ui,k)
def actual(ui,k):return G["actual"](ui,k)
def event(ui,**kw):return G["evt"](ui,**kw)
def key(ui,k,**kw):return G["key"](ui,k,**kw)
def field(ui):return c("field",ui)
def n(s):return len(s.encode())
def sha(b):return hashlib.sha256(b).hexdigest()
def bytes_(case,s):return (BOM if case["bom"] else b"")+s.encode()
def screen(ui,run,label):G["screen"](ui,run,label)
def mode(ui,view,shown=None):
 actual(ui,"mode-"+view);ui.tap("mode-"+view)
 if view=="preview":c("until",lambda:not node(ui,"input"),"Preview still exposes input")
 else:c("display",ui,shown)
 c("idle",ui)
def snapshot(raw,shown,sel):return dict(raw=raw,shown=shown,selection=list(sel))
def state(raw,shown,caret):return snapshot(raw,shown,(caret,caret))
def assert_native(ui,st):
 a=c("display",ui,st["shown"])
 assert a["text"]==st["shown"],("Linux actual field EOL/spelling differs",repr(a["text"]),repr(st["shown"]))
 c("selected",ui,st["selection"]);assert not node(ui,"live-pending") and not node(ui,"live-pending-cell")
 assert field(ui).get("focused"),"expected actual native field focus"
def record(ui,run,path,case,label,st,save=True):
 assert_native(ui,st)
 if save:
  key(ui,"s",cmd=True);c("until",lambda:path.read_bytes()==bytes_(case,st["raw"]),label+" actual source file differs",seconds=12)
  c("idle",ui);assert_native(ui,st)
 a=field(ui);data=dict(label=label,expected_raw_sha=sha(bytes_(case,st["raw"])),actual_raw_sha=sha(path.read_bytes()),
     expected_visible_sha=sha(st["shown"].encode()),actual_visible_sha=sha(a["text"].encode()),
     expected_selection=st["selection"],actual_selection=a.get("selection"),actual_caret=a.get("caret"),focused=a.get("focused"),save=save)
 screen(ui,run,label+"-window");(run/(label+"-tree.json")).write_text(json.dumps(ui.tree(),ensure_ascii=False,indent=2)+"\n")
 ui.newline_record(label,data);return data
@contextlib.contextmanager
def host(binary,run,case,*,existing=False,extra=(),watching=False):
 p=run/"Actual.md"
 if not existing:
  run.mkdir(parents=True);p.write_bytes(bytes_(case,case["initial"]["raw"]))
  if case.get("assets"):
   (run/"assets").mkdir();Image.new("RGB",(144,96),(88,61,194)).save(run/"assets/a.png")
 Inspector=H["bind"].__globals__["H"]["Inspector"]
 with Inspector(binary,run/("reopen-host" if existing else "host"),[p,*extra],watching=watching,autosave=False,
      size=case.get("size",(1120,860)),scale=case.get("scale",1),theme=case.get("theme","light"),duration=300) as ui:
  ui.rpc("hello",timeout=45)
  tl=runpy.run_path(str(Path(__file__).with_name("live-newline-trace.py")))["attach"]
  ui.newline_record=tl(ui,run,[p,*extra])
  try:yield ui,p
  except BaseException:
   suffix="-reopen"if existing else ""
   try:(run/("failure"+suffix+"-tree.json")).write_text(json.dumps(ui.tree(),ensure_ascii=False,indent=2)+"\n")
   except Exception:pass
   try:screen(ui,run,"failure"+suffix)
   except Exception:pass
   raise
def initial_pointer(ui,case):
 st=case["initial"];a,b=st["selection"]
 if case.get("table_gap"):
  g=field(ui)["rect"];lh=actual(ui,"live-table-cell-0-0-0-text")["rect"][3]
  for factor in (1.5,1.7,1.3,2.,1.):
   point=[g[0]+2,g[1]+g[3]-lh*factor]
   event(ui,type="tap",x=point[0],y=point[1]);c("idle",ui)
   if field(ui).get("selection")==[a,a]:break
  else:raise AssertionError(("actual pointer missed blank after grid",field(ui),point,a))
 else:
  point=c("pointer",ui,a)
  if a!=b:c("directed",ui,a,b)
 c("selected",ui,[a,b]);assert field(ui).get("focused");return point
def seed(ui,seed_path,text):
 H["bind"].__globals__["BD"]["seed_clipboard"](ui,seed_path,text)
 c("tap_tab",ui,"Actual.md")
def step_action(ui,action,marker,run,p,prior,case):
 if action in ("enter","shift"):
  key(ui,"Enter",shift=action=="shift")
 elif action=="type":
  event(ui,type="type",text=marker)
 elif action=="ime":
  event(ui,type="ime",preedit=marker,cursor=[n(marker),n(marker)]);c("idle",ui)
  assert p.read_bytes()==bytes_(case,prior["raw"])
  screen(ui,run,"actual-ime-preedit");event(ui,type="ime",commit=marker)
 elif action=="paste":
  key(ui,"v",cmd=True)
 else:raise ValueError(action)
 c("idle",ui)

def definitions():
 cases={}
 for eol,tag in [("\n","lf"),("\r\n","crlf")]:
  def add(label,raw,shown,a,b,steps,**kw):
   # a,b are authored visible character positions; byte offsets checked at the native caret.
   cases[label+"-"+tag]=dict(initial=snapshot(raw,shown,[n(shown[:a]),n(shown[:b])]),steps=steps,bom=kw.pop("bom",tag=="crlf"),**kw)
  def ordinary(label,raw,shown,sa,va,*,sb=None,vb=None,shift=False,reverse=False,action="type",marker="X",double=False,view="live",**kw):
   sb=sa if sb is None else sb;vb=va if vb is None else vb
   chosen=eol if "\n"in raw else "\n"
   r=raw[:sa]+chosen+raw[sb:];v=shown[:va]+chosen+shown[vb:];sr=sa+len(chosen);vr=va+len(chosen)
   steps=[dict(action="shift"if shift else"enter",marker="",state=state(r,v,n(v[:vr])))]
   if double:
    r=r[:sr]+chosen+r[sr:];v=v[:vr]+chosen+v[vr:];sr+=len(chosen);vr+=len(chosen)
    steps.append(dict(action="enter",marker="",state=state(r,v,n(v[:vr]))))
   final=r[:sr]+marker+r[sr:];visible=v[:vr]+marker+v[vr:]
   steps.append(dict(action=action,marker=marker,state=state(final,visible,n(visible[:vr+len(marker)]))))
   add(label,raw,shown,vb if reverse else va,va if reverse else vb,steps,view=view,**kw)
  raw="Earlier"+eol*2+"Before";ordinary("paragraph-eof",raw,raw,len(raw),len(raw))
  ordinary("shift-eof",raw,raw,len(raw),len(raw),shift=True)
  raw="Before"+eol*2+"After";ordinary("between",raw,raw,len("Before"),len("Before"),double=True,action="ime",marker="新增")
  at=len("Before")+len(eol);ordinary("existing-empty-row",raw,raw,at,at,action="paste",marker="粘贴",bom=tag=="lf")
  ordinary("shift-empty-row",raw,raw,at,at,shift=True,action="ime",marker="新")
  ordinary("exact-crlf-clipboard-new-row",raw,raw,at,at,action="paste",marker="ONE\r\nTWO")
  ordinary("exact-lf-clipboard-new-row",raw,raw,at,at,action="paste",marker="ONE\nTWO")
  ordinary("empty-file","","",0,0,action="ime",marker="新",bom=tag=="crlf")
  raw=eol+"Before"+eol*2+"After";ordinary("leading-blank",raw,raw,0,0)
  raw="Before"+eol*2;ordinary("trailing-blank",raw,raw,len(raw),len(raw))
  raw="Earlier"+eol*2+"Before 中文🙂 tail";at=raw.index("中文");end=at+len("中文🙂")
  ordinary("selection-forward",raw,raw,at,at,sb=end,vb=end,action="ime",marker="中")
  ordinary("selection-reverse",raw,raw,at,at,sb=end,vb=end,reverse=True,action="paste",marker="中文")
  ordinary("selection-shift-reverse",raw,raw,at,at,sb=end,vb=end,reverse=True,shift=True)
  for label,token,shown,assets,table in [
    ("quote-gap","> Quote","Quote",False,False),
    ("code-gap",eol.join(("\x60\x60\x60rust","let v = 1;","\x60\x60\x60")),"let v = 1;",False,False),
    ("table-gap",eol.join(("| A | B |","| --- | --- |","| one | two |")),"",False,True),
    ("math-gap",eol.join(("$$",r"\frac{1}{2}","$$")),"",False,False),
    ("image-gap","![Local](assets/a.png)","",True,False),
    ("mermaid-gap",eol.join(("\x60\x60\x60mermaid","flowchart TD","A[One] --> B[Two]","\x60\x60\x60")),"",False,False),
  ]:
   raw=token+eol*3+"After";v=shown+eol*3+"After"
   ordinary(label,raw,v,len(token)+len(eol)*2,len(shown)+len(eol)*2,assets=assets,table_gap=table,action="ime",marker="新")
  raw="# Heading"+eol*2+"After";v="Heading"+eol*2+"After";ordinary("heading-end",raw,v,len("# Heading"),len("Heading"))
  raw="**bold**"+eol*2+"After";v="bold"+eol*2+"After";ordinary("strong-end",raw,v,len("**bold**"),len("bold"),action="ime",marker="新")
  raw="[link](./a.md)"+eol*2+"After";v="link"+eol*2+"After";ordinary("link-end",raw,v,len("[link](./a.md)"),len("link"))
  raw="# Heading"+eol*2+"After";v="Heading"+eol*2+"After";after=eol+raw;vs=eol+v
  add("heading-leading-affinity",raw,v,0,0,[
    dict(action="enter",marker="",state=state(after,vs,n(eol))),
    dict(action="type",marker="X",state=state(eol+"# XHeading"+eol*2+"After",eol+"XHeading"+eol*2+"After",n(eol+"X")))],view="live")
  raw="> Quote"+eol*2+"After";v="Quote"+eol*2+"After";after="> Quote"+eol+"> "+eol*2+"After";vs="Quote"+eol*3+"After"
  for shift in [False,True]:
   add("quote-end"+("-shift"if shift else""),raw,v,5,5,[
    dict(action="shift"if shift else"enter",marker="",state=state(after,vs,n("Quote"+eol))),
    dict(action="ime",marker="新",state=state("> Quote"+eol+"> 新"+eol*2+"After","Quote"+eol+"新"+eol*2+"After",n("Quote"+eol+"新")))],view="live")
  raw="> Quote"+eol+"> ";v="Quote"+eol;after="> Quote"+eol*2;vs="Quote"+eol*2
  add("quote-empty-exit",raw,v,len(v),len(v),[
    dict(action="enter",marker="",state=state(after,vs,n(vs))),
    dict(action="ime",marker="新",state=state(after+"新",vs+"新",n(vs+"新")))],view="live")
  add("sole-empty-quote","> ","",0,0,[dict(action="enter",marker="",state=state("","",0)),
      dict(action="ime",marker="新",state=state("新","新",n("新")))],view="live")
  # Existing list continuation is one exact source transaction, then another
  # independent input transaction in the new unselected list body.
  for label,raw,shown,after,v in [
      ("ordered-next","009) First"+eol+"010) 中文","First"+eol+"中文","009) First"+eol+"010) 中文"+eol+"011) ","First"+eol+"中文"+eol),
      ("nested-task","- Parent"+eol+"  - [X] Child","Parent"+eol+"Child","- Parent"+eol+"  - [X] Child"+eol+"  - [ ] ","Parent"+eol+"Child"+eol),
  ]:
   add(label,raw,shown,len(shown),len(shown),[
    dict(action="enter",marker="",state=state(after,v,n(v))),
    dict(action="ime",marker="新",state=state(after+"新",v+"新",n(v+"新")))],view="live")
  for label,raw,vis,a,b in [
      ("list-word-split","- Item tail"+eol*2+"After","Item tail"+eol*2+"After",4,4),
      ("list-selected-split","- Item chosen tail"+eol*2+"After","Item chosen tail"+eol*2+"After",len("Item chosen"),4),
  ]:
   after="- Item"+eol+"-  tail"+eol*2+"After";vs="Item"+eol+"tail"+eol*2+"After";caret=n("Item"+eol)
   add(label,raw,vis,a,b,[dict(action="enter",marker="",state=state(after,vs,caret)),
      dict(action="ime",marker="新",state=state("- Item"+eol+"-  新tail"+eol*2+"After","Item"+eol+"新tail"+eol*2+"After",caret+n("新")))],view="live")
  # Explicitly authored blank paragraph targets; no expected source derived
  # from product parser or observed outcome.
  for label,raw,shown,at,after,vs,sc,vc in [
      ("list-exit-middle","- Item"+eol+"- "+eol*2+"After","Item"+eol*3+"After",len("Item")+len(eol),
       "- Item"+eol*4+"After","Item"+eol*4+"After",len("- Item")+2*len(eol),len("Item")+2*len(eol)),
      ("list-exit-eof","- Item"+eol+"- ","Item"+eol,len("Item")+len(eol),
       "- Item"+eol*2,"Item"+eol*2,len("- Item")+2*len(eol),len("Item")+2*len(eol)),
      ("nested-exit-eof","- Parent"+eol+"  - Leaf"+eol+"  - ","Parent"+eol+"Leaf"+eol,len("Parent"+eol+"Leaf"+eol),
       "- Parent"+eol+"  - Leaf"+eol*2,"Parent"+eol+"Leaf"+eol*2,len("- Parent"+eol+"  - Leaf"+eol*2),len("Parent"+eol+"Leaf"+eol*2)),
      ("sole-empty-item","- ","",0,"","",0,0),
      ("reuse-spare-blank","- Item"+eol+"- "+eol*3+"After","Item"+eol*4+"After",len("Item")+len(eol),
       "- Item"+eol*4+"After","Item"+eol*4+"After",len("- Item")+2*len(eol),len("Item")+2*len(eol)),
  ]:
   marker="新";fin=after[:sc]+marker+after[sc:];vf=vs[:vc]+marker+vs[vc:]
   add(label,raw,shown,at,at,[dict(action="enter",marker="",state=state(after,vs,n(vs[:vc]))),
      dict(action="ime",marker=marker,state=state(fin,vf,n(vs[:vc])+n(marker)))],view="live")
  for label,raw,shown,at,after,vs,sc,vc in [
      ("exit-following-bullet","- Item"+eol+"- "+eol+"- Next","Item"+eol*2+"Next",len("Item")+len(eol),
       "- Item"+eol*3+"- Next","Item"+eol*3+"Next",len("- Item")+2*len(eol),len("Item")+2*len(eol)),
      ("exit-following-ordered","3. First"+eol+"4. "+eol+"5. Last","First"+eol*2+"Last",len("First")+len(eol),
       "3. First"+eol*4+"5. Last","First"+eol*4+"Last",len("3. First")+2*len(eol),len("First")+2*len(eol)),
  ]:
   marker="新";fin=after[:sc]+marker+after[sc:];vf=vs[:vc]+marker+vs[vc:]
   add(label,raw,shown,at,at,[dict(action="enter",marker="",state=state(after,vs,n(vs[:vc]))),
      dict(action="ime",marker=marker,state=state(fin,vf,n(vs[:vc])+n(marker)))],view="live")
  raw="中文和英文混合宽度 narrow words wrap around several times "*3+"Before"+eol*2+"After"
  at=raw.index("Before")+len("Before")
  ordinary("wrapped-cjk-narrow",raw,raw,at,at,action="ime",marker="新",size=(620,720),scale=1.5,wrap=True)
  if tag=="crlf":
   raw="First\r\n\r\nBefore\n\nAfter";at=raw.index("Before")+6
   after=raw[:at]+"\n"+raw[at:];fin=after[:at+1]+"X"+after[at+1:]
   add("mixed-local-eol",raw,raw,at,at,[dict(action="enter",marker="",state=state(after,after,n(after[:at+1]))),
       dict(action="type",marker="X",state=state(fin,fin,n(after[:at+1])+1))],view="live",bom=False)
  raw="Earlier"+eol*2+"Before";ordinary("source-enter-control",raw,raw,len(raw),len(raw),view="editor")
  ordinary("split-enter-control",raw,raw,len(raw),len(raw),view="split")
 return cases

def normal(binary,run,case):
 steps=case["steps"];initial=case["initial"];paste=next((i["marker"]for i in steps if i["action"]=="paste"),None);extra=[]
 if paste is not None:
  seed_path=run.parent/(run.name+"-Clipboard.md");seed_path.write_bytes(BOM+paste.encode());extra=[seed_path]
 with host(binary,run,case,extra=extra)as(ui,p):
  if extra:seed(ui,seed_path,paste)
  mode(ui,case["view"],initial["shown"])
  if case.get("wrap"):
   g0=c("caret_at",ui,0);r0=field(ui)["rect"];ga=c("caret_at",ui,initial["selection"][0]);ra=field(ui)["rect"]
   delta=(ga[1]-ra[1])-(g0[1]-r0[1]);assert delta>=.9*max(g0[3],ga[3]),("actual wrap not verified",g0,ga,delta)
   screen(ui,run,"real-narrow-wrapped-caret")
  pointer=initial_pointer(ui,case)
  assert p.read_bytes()==bytes_(case,initial["raw"])
  observations=[record(ui,run,p,case,"initial-real-selection",initial,save=False)]
  prior=initial
  for i,step in enumerate(steps):
   step_action(ui,step["action"],step["marker"],run,p,prior,case)
   st=step["state"];observations.append(record(ui,run,p,case,f"after-operation-{i}",st));prior=st
  states=[initial]+[i["state"]for i in steps]
  # Real Live field shortcuts, NOT an internal editor.undo() or a switch to
  # Source to repair a lost selection. Every discrete native action one step.
  for i,st in reversed(list(enumerate(states[:-1]))):
   key(ui,"z",cmd=True);c("idle",ui);record(ui,run,p,case,f"actual-undo-{i}",st)
  for i,st in enumerate(states[1:]):
   key(ui,"z",cmd=True,shift=True);c("idle",ui);record(ui,run,p,case,f"actual-redo-{i}",st)
  final=states[-1];mode(ui,"editor",final["raw"]);screen(ui,run,"canonical-source-view")
  assert p.read_bytes()==bytes_(case,final["raw"]);mode(ui,"preview");screen(ui,run,"actual-preview-view")
  mode(ui,"live",final["shown"]);screen(ui,run,"actual-live-return")
  assert p.read_bytes()==bytes_(case,final["raw"])
 with host(binary,run,case,existing=True)as(ui,p):
  mode(ui,"editor",final["raw"]);assert p.read_bytes()==bytes_(case,final["raw"])
  mode(ui,"live",final["shown"]);screen(ui,run,"actual-reopen-live")
 return dict(pointer=pointer,transactions=len(steps),expected=steps,observations=observations,live_undo_redo=True,source_preview_live_reopen=True)

def refusal(binary,run,which):
 if which=="protect-full-style":
  raw="**Bold**";shown="Bold";pairs=[0,n(shown)]
 elif which=="protect-object":
  raw="Before\n\n![Local](assets/a.png)\n\nAfter";shown="Before\n\n\n\nAfter";pairs=[0,n(shown)]
 elif which=="ordered-overflow":
  raw="999999999. Last";shown="Last";pairs=[n(shown),n(shown)]
 elif which=="cross-code":
  raw="Before\n\n\x60\x60\x60rust\nlet x=1;\n\x60\x60\x60\n\nAfter";shown="Before\n\nlet x=1;\n\nAfter";pairs=[0,n(shown)]
 else:raise ValueError(which)
 case=dict(initial=snapshot(raw,shown,pairs),bom=True,assets=which=="protect-object")
 with host(binary,run,case)as(ui,p):
  mode(ui,"live",shown)
  if pairs[0]!=pairs[1]:
   ui.tap("input");key(ui,"a",cmd=True);c("selected",ui,pairs)
  else:c("pointer",ui,pairs[0]);c("selected",ui,pairs)
  record(ui,run,p,case,"before-refused-enter",case["initial"],save=False)
  key(ui,"Enter");c("idle",ui)
  record(ui,run,p,case,"after-refused-enter",case["initial"])
  key(ui,"z",cmd=True);c("idle",ui);assert field(ui)["text"]==shown and p.read_bytes()==bytes_(case,raw)
  screen(ui,run,"refusal-undo-no-source-change")
 return dict(explicit_refusal=True,source_exact=True,selection=pairs)

def ime_enter(binary,run):
 raw="Before\r\n\r\nAfter";case=dict(initial=state(raw,raw,6),bom=True)
 with host(binary,run,case)as(ui,p):
  mode(ui,"live",raw);c("pointer",ui,6);c("selected",ui,[6,6])
  record(ui,run,p,case,"before-composition",case["initial"],save=False)
  event(ui,type="ime",preedit="候选",cursor=[n("候选"),n("候选")]);c("idle",ui);screen(ui,run,"active-preedit")
  key(ui,"Enter");c("idle",ui);screen(ui,run,"enter-during-composition")
  assert p.read_bytes()==bytes_(case,raw)
  event(ui,type="ime",commit="新");c("idle",ui)
  wanted="Before新\r\n\r\nAfter";st=state(wanted,wanted,n("Before新"));record(ui,run,p,case,"committed-ime-only",st)
  key(ui,"Enter");c("idle",ui);entered="Before新\r\n\r\n\r\nAfter";record(ui,run,p,case,"subsequent-enter",state(entered,entered,n("Before新\r\n")))
  key(ui,"z",cmd=True);c("idle",ui);record(ui,run,p,case,"undo-only-linebreak",st)
  key(ui,"z",cmd=True);c("idle",ui);record(ui,run,p,case,"undo-ime",case["initial"])
 return dict(native_composition_return_preserved=True,source_exact=True,separate_undo=True)

def selection_only(binary,run):
 raw="Before\r\nAfter";case=dict(initial=snapshot(raw,raw,(8,6)),bom=True,view="live")
 with host(binary,run,case)as(ui,p):
  mode(ui,"live",raw);initial_pointer(ui,case);record(ui,run,p,case,"before-exact-eol-replacement",case["initial"],save=False)
  stamp=p.stat().st_mtime_ns
  key(ui,"Enter");c("idle",ui);record(ui,run,p,case,"collapsed-selection-no-source-write",state(raw,raw,8),save=False)
  assert p.read_bytes()==bytes_(case,raw) and p.stat().st_mtime_ns==stamp
  key(ui,"z",cmd=True);c("idle",ui);assert field(ui)["text"]==raw and p.stat().st_mtime_ns==stamp
  record(ui,run,p,case,"no-undo-point-created",state(raw,raw,8),save=False)
 return dict(no_new_content_revision=True,exact_file=True,selection=[8,8])

def external_dirty_guard(binary,run):
 import os
 raw="Before\r\n\r\nAfter";case=dict(initial=state(raw,raw,6),bom=True)
 with host(binary,run,case,watching=True)as(ui,p):
  mode(ui,"live",raw);c("pointer",ui,6);event(ui,type="type",text="X");c("idle",ui)
  local="BeforeX\r\n\r\nAfter";c("display",ui,local);c("selected",ui,[7,7]);assert p.read_bytes()==bytes_(case,raw)
  fresh="Newer external source\r\n";temp=run/"external-replacement.tmp";temp.write_bytes(bytes_(case,fresh));os.replace(temp,p)
  c("until",lambda:node(ui,"external-conflict"),"actual file watcher conflict missing",seconds=15)
  c("display",ui,local);c("selected",ui,[7,7]);screen(ui,run,"external-conflict-before-return")
  key(ui,"Enter");c("idle",ui);c("display",ui,local);c("selected",ui,[7,7]);assert not node(ui,"live-pending")
  assert p.read_bytes()==bytes_(case,fresh);screen(ui,run,"external-conflict-refused-return")
  key(ui,"s",cmd=True);c("idle",ui);assert p.read_bytes()==bytes_(case,fresh)
  screen(ui,run,"newer-disk-never-overwritten")
  ui.newline_record("external-conflict-guard",dict(expected_disk_sha=sha(bytes_(case,fresh)),actual_disk_sha=sha(p.read_bytes()),expected_local_sha=sha(local.encode()),actual_local_sha=sha(field(ui)["text"].encode()),selection=field(ui).get("selection")))
 return dict(newer_disk_exact=True,local_draft_preserved=True)
def pending_guard(binary,run):
 raw="# Heading\n\n**Known**";shown="Heading\n\nKnown";case=dict(initial=state(raw,shown,0),bom=True)
 with host(binary,run,case)as(ui,p):
  mode(ui,"live",shown);ui.tap("input");key(ui,"a",cmd=True)
  c("selected",ui,[0,n(shown)]);event(ui,type="paste",text="Replacement");c("idle",ui)
  c("until",lambda:node(ui,"live-pending"),"actual uncommitted input guard missing")
  screen(ui,run,"pending-input-before-return");assert p.read_bytes()==bytes_(case,raw)
  key(ui,"Enter");c("idle",ui);assert node(ui,"live-pending") and p.read_bytes()==bytes_(case,raw)
  screen(ui,run,"pending-input-after-refused-return")
  actual(ui,"live-discard");ui.tap("live-discard");c("idle",ui);assert not node(ui,"live-pending")
  mode(ui,"editor",raw);assert p.read_bytes()==bytes_(case,raw)
 return dict(pending_retained=True,discard_source_exact=True)

def exact_limit(binary,run):
 line="A local document line. "+"x"*105+"\n";raw=(line*2100)[:256*1024]
 case=dict(initial=state(raw,raw,n(raw)),bom=False)
 with host(binary,run,case)as(ui,p):
  mode(ui,"live",raw);ui.tap("input");key(ui,"End",cmd=True);c("selected",ui,[n(raw),n(raw)])
  record(ui,run,p,case,"exact-limit-at-end",case["initial"],save=False)
  key(ui,"Enter");c("idle",ui);record(ui,run,p,case,"exact-limit-denied",case["initial"])
  key(ui,"z",cmd=True);c("idle",ui);assert p.read_bytes()==bytes_(case,raw) and field(ui)["text"]==raw
 return dict(limit_bytes=n(raw),source_exact=True)

def list_soft_escape(binary,run,*,hidden,selected):
 raw="- Item chosen tail\r\n\r\nAfter";shown="Item chosen tail\r\n\r\nAfter"
 pair=[n("Item chosen"),n("Item")]if selected else [4,4]
 case=dict(initial=snapshot(raw,shown,pair),bom=True,view="live")
 with host(binary,run,case)as(ui,p):
  mode(ui,"live",shown)
  if hidden:
   settings=runpy.run_path(str(Path(__file__).with_name("verify-live-table-structure.py")))
   settings["c"].__globals__["H"]=H
   ui.tap("more");ui.tap("settings");actual(ui,"settings-content");settings["settings_click"](ui,"source",False)
   pref=run/"host/state/view-modes-v1";expected=b"nomder-view-modes-v1 source=0 live=1 split=1 preview=1\n"
   c("until",lambda:pref.is_file()and pref.read_bytes()==expected,"actual hidden Source preference missing")
   ui.tap("settings-back");c("until",lambda:not node(ui,"settings-back")and not node(ui,"mode-editor"),"Source still visible")
  initial_pointer(ui,case);record(ui,run,p,case,"before-unsupported-list-soft-return",case["initial"],save=False)
  key(ui,"Enter",shift=True);c("idle",ui)
  record(ui,run,p,case,"list-soft-return-must-refuse",case["initial"])
  actual(ui,"live-line-break-source")
  ui.tap("live-line-break-source");c("display",ui,raw);c("selected",ui,[a+2 for a in pair])
  assert p.read_bytes()==bytes_(case,raw);screen(ui,run,"explicit-source-fallback-exact-selection")
  if hidden:assert pref.read_bytes()==expected
  mode(ui,"live",shown);c("pointer",ui,pair[0]);c("selected",ui,[pair[0],pair[0]])
  if selected:c("directed",ui,*pair)
  if hidden:assert not node(ui,"mode-editor")and pref.read_bytes()==expected
  assert not node(ui,"live-line-break-source"),"stale refused mode's Source action remained"
  assert p.read_bytes()==bytes_(case,raw);screen(ui,run,"returned-live-no-source-preference-change")
 return dict(explicit_soft_list_refusal=True,source_selection=[a+2 for a in pair],hidden_preference_unchanged=hidden,exact_file=True)

def case_logs(folder):
 rows=[]
 for log in folder.rglob("nomder-app.log"):
  for line in log.read_text(errors="ignore").splitlines():
   try:r=json.loads(line)
   except ValueError:continue
   if r.get("target")=="live_input":rows.append(r)
 return rows
def assert_actual_events(name,case,folder):
 rows=case_logs(folder)
 def entries(event,outcome=None):
  return [r["fields"]for r in rows if r.get("event")==event and (outcome is None or r["fields"].get("outcome")==outcome)]
 for x in entries("line_break","accepted")+entries("history","accepted")+entries("paste","accepted"):
  assert x["source_rev_after"]!=x["source_rev_before"],("false content commit diagnostic",name,x)
 if case is not None:
  if case["view"]!="live":
   assert not entries("line_break","accepted"),"Source/Split routing must not enter the Live planner"
   return
  steps=case["steps"];breaks=[x for x in steps if x["action"] in ("enter","shift")]
  actual_breaks=entries("line_break","accepted")
  assert len(actual_breaks)==len(breaks),(name,"missing/duplicate actual Return event",actual_breaks)
  for expected,observed in zip(breaks,actual_breaks):
   route=observed["route"]
   if name.startswith(("ordered-next","nested-task","list-word-split","list-selected-split")):expected_route="list_continue"
   elif name.startswith(("list-exit","nested-exit","sole-empty-item","reuse-spare-blank","exit-following")):expected_route="list_exit"
   elif name.startswith("quote-end"):expected_route="quote_continue"
   elif name.startswith(("quote-empty-exit","sole-empty-quote")):expected_route="quote_exit"
   else:expected_route=expected["action"] if expected["action"]=="shift" else "plain"
   assert route==expected_route,(name,route,expected_route,observed)
   assert observed["gesture"]==("shift"if expected["action"]=="shift"else"plain"),observed
   assert observed["eol"] in ("lf","crlf"),observed
  histories=entries("history","accepted")
  assert Counter(x["operation"]for x in histories)=={"undo":len(steps),"redo":len(steps)},(name,histories)
  pasted=[x for x in steps if x["action"]=="paste"and "\r\n"in x["marker"]]
  for x in pasted:
   matches=[f for f in entries("paste","accepted") if f.get("route")=="exact_eol_payload" and f.get("payload_bytes")==n(x["marker"])]
   assert len(matches)==1,(name,"actual exact multiline clipboard diagnostic missing",matches)
 elif name=="selected-exact-eol-no-history":
  x=entries("line_break","selection_only");assert len(x)==1 and x[0]["source_rev_before"]==x[0]["source_rev_after"],x
  assert not entries("history","accepted")
 elif name=="ime-confirmation-enter":
  # Pinned Rune runtime/input/keys.rs suppresses Return/Escape before
  # *any* application hook during native composition. It is not an app
  # refusal and must not acquire a fabricated application log receipt.
  # Verify the actual dispatched first Enter, focus/caret/preedit and disk
  # identity, the actual subsequent native commit and the second Enter.
  from datetime import datetime,timedelta
  timeline=[json.loads(line)for line in (folder/"actual-action-timeline.jsonl").read_text().splitlines()]
  actions={r["sequence"]:r for r in timeline if r["kind"]=="before_real_action"}
  presented={r["sequence"]:r for r in timeline if r["kind"]=="after_real_action"}
  def exactly_one(pred):
   found=[(i,r) for i,r in actions.items()if any(pred(e)for e in r["action"]["events"])]
   assert len(found)==1,found
   return found[0]
  pre,pre_action=exactly_one(lambda e:e.get("type")=="ime" and "preedit"in e)
  commit,commit_action=exactly_one(lambda e:e.get("type")=="ime" and "commit"in e)
  returns=[i for i,r in actions.items()if any(e.get("type")=="key" and e.get("name")=="Enter"for e in r["action"]["events"])]
  assert len(returns)==2 and pre<returns[0]<commit<returns[1],(pre,returns,commit)
  first,second=returns
  active=actions[first]["observed"];after=presented[first]["observed"]
  assert active["input"]["focused"] and active["input"]["selection"]==[6,6]
  assert active["input"]["visible_content"]=={"bytes":n("Before候选\r\n\r\nAfter"),"sha256":sha("Before候选\r\n\r\nAfter".encode())},active
  assert active["input"]==after["input"] and active["disk_sha256"]==after["disk_sha256"],(active,after)
  assert presented[pre]["observed"]["input"]==active["input"]
  assert presented[first]["ack"]["dispatched"]==1 and presented[first]["ack"]["presented"]
  assert actions[commit]["observed"]["input"]==after["input"]
  assert presented[commit]["observed"]["input"]["visible_content"]=={"bytes":18,"sha256":sha("Before新\r\n\r\nAfter".encode())}
  accepted=[r for r in rows if r["event"]=="line_break"and r["fields"].get("outcome")=="accepted"]
  assert len(accepted)==1 and accepted[0]["fields"]["source_bytes_before"]==18 and accepted[0]["fields"]["source_bytes_after"]==20,rows
  def when(x):return datetime.fromisoformat(x.replace("Z","+00:00"))
  # Timestamp resolution of application log is milliseconds. Its real
  # publication must occur during the second key action after commit.
  accepted_time=when(accepted[0]["ts"])
  assert when(presented[commit]["timestamputc"])<accepted_time
  assert when(actions[second]["timestamputc"])-timedelta(milliseconds=1)<=accepted_time<=when(presented[second]["timestamputc"]),(actions[second],accepted,presented[second])
  assert all(x["source_rev_before"]==x["source_rev_after"]for x in entries("line_break","ime_deferred"))
  assert [x["operation"]for x in entries("history","accepted")]==["undo","undo"],rows
 elif name.startswith("list-soft-source-escape"):
  x=entries("line_break","structural");y=entries("source_escape","opened_exact_selection")
  assert len(x)==1 and x[0]["source_rev_before"]==x[0]["source_rev_after"] and len(y)==1,(name,x,y,rows)
 elif name=="exact-live-limit":
  rejected=entries("line_break","limit");assert len(rejected)==1 and rejected[0]["source_rev_before"]==rejected[0]["source_rev_after"],rejected
 elif name=="external-conflict-enter":
  rejected=entries("line_break","external_conflict")
  assert len(rejected)==1 and rejected[0]["source_rev_before"]==rejected[0]["source_rev_after"],(name,rejected)
 elif name in ("protect-full-style","protect-object","ordered-overflow","cross-code"):
  rejected=[f for f in entries("line_break")if f.get("outcome")in ("structural","boundary","stale","commit_refused")]
  assert len(rejected)==1 and rejected[0]["source_rev_before"]==rejected[0]["source_rev_after"],(name,rejected,rows)
  assert not entries("history","accepted")

def main():
 p=argparse.ArgumentParser();p.add_argument("binary",type=Path);p.add_argument("out",type=Path);p.add_argument("--expected-version",required=True);p.add_argument("--elf-sha",required=True);p.add_argument("--case",action="append");a=p.parse_args()
 bind(Path(__file__).resolve().parent);assert sha(a.binary.read_bytes())==a.elf_sha;a.out.mkdir()
 cases=definitions();plan={name:lambda b,r,d=case:normal(b,r,d)for name,case in cases.items()}
 for name in ("protect-full-style","protect-object","ordered-overflow","cross-code"):plan[name]=lambda b,r,n=name:refusal(b,r,n)
 plan["ime-confirmation-enter"]=ime_enter
 plan["selected-exact-eol-no-history"]=selection_only
 plan["external-conflict-enter"]=external_dirty_guard
 plan["existing-pending-enter"]=pending_guard
 plan["exact-live-limit"]=exact_limit
 plan["list-soft-source-escape-caret"]=lambda b,r:list_soft_escape(b,r,hidden=False,selected=False)
 plan["list-soft-source-escape-hidden-reverse"]=lambda b,r:list_soft_escape(b,r,hidden=True,selected=True)
 ok={};failed={}
 for name in a.case or plan:
  try:
   outcome=plan[name](a.binary,a.out/name)
   assert_actual_events(name,cases.get(name),a.out/name)
   ok[name]=outcome;print(name,"PASS",flush=True)
  except Exception as e:failed[name]=repr(e);traceback.print_exc()
  # Each completed window is recoverable even if the runner is interrupted.
  # A partial receipt never qualifies as full acceptance.
  partial=a.out/"partial.json.tmp"
  partial.write_text(json.dumps(dict(elf_sha=a.elf_sha,version=a.expected_version,planned=list(a.case or plan),groups=ok,failures=failed,complete_acceptance=False),ensure_ascii=False,indent=2)+"\n")
  partial.replace(a.out/"partial.json")
 starts=list(a.out.rglob("nomder-app.log"));stderr=list(a.out.rglob("stderr.log"))
 if not starts or len(starts)!=len(stderr)or not all(a.expected_version in l.read_text(errors="ignore")for l in starts)or not all("lvp_icd.json"in l.read_text(errors="ignore")or"libvulkan_lvp"in l.read_text(errors="ignore")for l in stderr):
  failed["startup"]="actual version or Vulkan proof missing"
 events=[]; prohibited=[]
 for log in starts:
  for line in log.read_text(errors="ignore").splitlines():
   try:r=json.loads(line)
   except ValueError:continue
   if r.get("target")!="live_input":continue
   f=r.get("fields",{});events.append(dict(event=r.get("event"),fields=f))
   # An allowlist is stronger than searching recognizable fixture text:
   # any unknown field or non-enumerated string is a privacy failure.
   numeric={"model","field_model","field_rev","input_epoch","source_rev_before","source_rev_after","source_bytes_before","source_bytes_after","source_anchor_before","source_focus_before","visible_anchor_before","visible_focus_before","source_anchor_after","source_focus_after","visible_anchor_after","visible_focus_after","elapsed_us","payload_bytes"}
   strings={"mode":{"live"},"target_mode":{"source"},"gesture":{"plain","shift"},"route":{"none","plain","shift","list_continue","list_exit","quote_continue","quote_exit","code","exact_eol_payload"},"eol":{"none","lf","crlf"},"operation":{"undo","redo"},"outcome":{"accepted","selection_only","noop","ime_deferred","ime_cancelled","ime_guard","pending","external_conflict","modal","limit","boundary","structural","stale","commit_refused","opened_exact_selection","not_exact"}}
   for k,v in f.items():
    if not ((k in numeric and type(v)is int and v>=0)or (k in strings and isinstance(v,str)and v in strings[k])):prohibited.append((k,v))
 if prohibited:failed["privacy"]="line_break diagnostics included private payload fields"
 counts=Counter((e["event"],e["fields"].get("outcome"),e["fields"].get("route"))for e in events)
 (a.out/"result.json").write_text(json.dumps(dict(elf_sha=a.elf_sha,version=a.expected_version,groups=ok,failures=failed,actual_startups=len(starts),live_input_events=events,event_counts=[[*k,v]for k,v in counts.items()]),ensure_ascii=False,indent=2)+"\n")
 print("actual native group count",len(ok),"failures",len(failed),"real startup records",len(starts),"privacy violations",len(prohibited),flush=True)
 if failed:raise SystemExit(1)
if __name__=="__main__":main()
