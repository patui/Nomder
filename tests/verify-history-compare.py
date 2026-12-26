#!/usr/bin/env python3
"""Genuine H3 read-only product gate. Final restore/mapping/Undo and full-editor gates remain separate."""
import argparse, hashlib, importlib.util, json, tempfile, time
from pathlib import Path
from PIL import Image
HERE=Path(__file__).resolve().parent
def imported(name,path):
    spec=importlib.util.spec_from_file_location(name,path);obj=importlib.util.module_from_spec(spec);spec.loader.exec_module(obj);return obj
inspector=imported('nomder_history_compare_inspector',HERE/'verify-file-watch.py')
visual=imported('nomder_history_compare_visual',HERE/'verify-history-visual.py')
def hashfile(path): return hashlib.sha256(path.read_bytes()).hexdigest()
def wait(read,why):
    until=time.monotonic()+20
    while time.monotonic()<until:
        v=read()
        if v:return v
        time.sleep(.045)
    raise AssertionError(why)
def key(ui,key,**mods):ui.rpc('input',{'events':[dict(t=0,type='key',name=key,**mods)]})
def node(ui,key):return next((n for n in ui.tree() if n.get('key')==key),None)
def open_history(ui):
    if node(ui,"mode-history"): # old released binary during red comparison only
        ui.tap("mode-history");return
    import re
    # A native window may answer the first inspector query before mounting
    # the active document. Wait for its pane, preserving the uniqueness check.
    pane=re.compile(r"^(?:editor-scroll|scroll|continuous-scroll)-(\d+)(?:-\d+)?$")
    ids=wait(lambda:{m.group(1) for n in ui.tree() if (m:=pane.match(n.get("key") or ""))},
             "active document did not mount")
    assert len(ids)==1,("active document not found",ids)
    ui.rpc("input",{"events":[dict(t=0,type="tap",button="secondary",key="select-"+next(iter(ids)))]})
    wait(lambda:node(ui,"tab-local-history"),"no tab history command")
    ui.tap("tab-local-history")
def tap(ui,k):
    if k=="mode-history" or k=="tab-local-history":open_history(ui);return
    wait(lambda:node(ui,k),'no key '+k);ui.tap(k)
def replace(ui,k,value):
    tap(ui,k);key(ui,'a',cmd=True)
    # Large synthetic history fixtures are pasted through the real native input path.
    # The goal is exact on-disk bytes and diff beyond 8 KiB, not typing throughput.
    if len(value)>1500:
        ui.rpc('input',{'events':[dict(t=0,type='paste',text=value)],'timeout':60},timeout=70)
    else:
        ui.rpc('input',{'events':[dict(t=0,type='type',text=value)],'timeout':30},timeout=35)

def rows(ui):return {e['key']:e for e in ui.tree() if (e.get('key') or '').startswith('history-item-')}
def text_(ui,needle):return any(needle in (n.get('text') or '') for n in ui.tree())
def paint(ui,out,stem):
    import shutil
    p=(out/(stem+'.png')).resolve();capture=(ui.folder/(stem+'.png')).resolve()
    # Inspector deliberately confines framebuffer writes to its own working dir.
    ui.rpc('snap',{'path':str(capture),'rect':[0,0,*ui.size]})
    if capture!=p:shutil.copyfile(capture,p)
    tree=ui.tree();(out/(stem+'.json')).write_text(json.dumps(tree,ensure_ascii=False),'utf-8')
    im=Image.open(p).convert('RGB')
    # Inspector gives physical pixels (DPI2 on this Vulkan host), tree uses logical points.
    # Preserve raw framebuffer; compare only after exact whole-window 2x normalization.
    if im.size==(ui.size[0]*2,ui.size[1]*2):
        im=im.resize(ui.size,Image.Resampling.LANCZOS)
        im.save(out/(stem+'-logical.png'))
    assert im.size==ui.size,(im.size,ui.size)
    return im,tree
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','editor-reference','history-reference','out'):p.add_argument('--'+name,required=True,type=Path)
    a=p.parse_args();out=a.out.resolve();out.mkdir(parents=True,exist_ok=False);exe=a.binary.resolve()
    want={a.editor_reference:'9a9be0a3294ec2f291f8c896798b74ffc48e359a80a86cdd9fe551443c6d5ddd',a.history_reference:'08e86fb232944a2b6cd4493426bd20840781acd200d661d0ec0a7e07509bf122'}
    for f,sha in want.items(): assert hashfile(f)==sha and Image.open(f).size==(1720,1020),'unexpected concept reference'
    before=(HERE/'history-before.md').read_text();after=(HERE/'history-after.md').read_text()
    with tempfile.TemporaryDirectory(prefix='nomder-real-history-compare-') as tmp:
        tmp=Path(tmp);state=tmp/'profile';state.mkdir();doc=tmp/'Architecture.md';doc.write_text(before)
        # Seed from the actual editor, not a handcrafted history index. Each distinct save is observable on disk.
        with inspector.Inspector(exe,tmp/'run',[doc],state=state,autosave=True,size=(1720,1020),duration=360) as ui:
            tap(ui,'mode-editor')
            for txt in (before+'\nDraft review.\n',before+'\nDraft review revised.\n',after):
                replace(ui,'input',txt)
                wait(lambda:doc.read_text()==txt,'actual autosave timeout')
                key(ui,'s',cmd=True) # Deliberate version seed, not each automatic save.
            tap(ui,'mode-split');editor,et=paint(ui,out,'editor');visual.pair(Image.open(a.editor_reference).convert('RGB'),editor,out/'editor')
            original=hashfile(doc);tap(ui,'tab-local-history');wait(lambda:len(rows(ui))>=3,'actual historical changes missing after hiding current duplicate')
            ids=sorted(rows(ui),key=lambda k:int(k.rsplit('-',1)[1]))
            tap(ui,ids[0]);wait(lambda:node(ui,'history-native-diff') or text_(ui,'changes'),'real Rune diff not visible')
            wait(lambda:text_(ui,'changes') and not text_(ui,'Comparing versions…'),'diff still pending')
            image,tree=paint(ui,out,'history')
            metrics=visual.geom(tree,image,(0,97),completed=False)
            visual.pair(Image.open(a.history_reference).convert('RGB'),image,out/'history')
            actions=[n for n in tree if (n.get('key') or '').startswith('history-hunk-')]
            assert len(actions)>=2 and len({n['key'] for n in actions})==len(actions),'verified native change controls missing or duplicated'
            tap(ui,'history-next');tap(ui,'history-previous')
            # Search real indexed metadata. A nonexistent query must not leave a stale comparison selected.
            replace(ui,'history-search','NO-SUCH-HISTORY-MARKER')
            wait(lambda:text_(ui,'No matching versions') and not rows(ui),'search did not filter')
            replace(ui,'history-search','Original on disk')
            wait(lambda:len(rows(ui))==1,'real label filter missing')
            tap(ui,'history-back');wait(lambda:not node(ui,'history-sidebar'),'history not closed')
            assert hashfile(doc)==original,'read-only browsing changed original'
            # A difference past 8 KiB must be visible: never compare the H2 abbreviated preview.
            tap(ui,'mode-editor')
            prefix=''.join(f'Design marker {i:04d}\n' for i in range(700))
            old=prefix+'BEYOND_HEAD_OLD\n';new=prefix+'BEYOND_HEAD_NEW\n'
            for txt in (old,new):
                replace(ui,'input',txt);wait(lambda:doc.read_text()==txt,'long autosave timeout')
                key(ui,'s',cmd=True)
                if txt==old:
                    tab=next(x for x in ui.tree() if x.get('role')=='tab' and x.get('label')=='Architecture.md')
                    ui.rpc('input',{'events':[dict(t=0,type='tap',button='secondary',key=tab['key'])]})
                    tap(ui,'tab-create-snapshot');replace(ui,'history-snapshot-name','Beyond head old')
                    tap(ui,'history-create-apply');wait(lambda:not node(ui,'history-snapshot-name'),'named exact long receipt missing')
            tap(ui,'tab-local-history');wait(lambda:len(rows(ui))>=5,'new revisions missing')
            replace(ui,'history-search','Beyond head old')
            wait(lambda:len(rows(ui))==1,'exact old long snapshot missing');tap(ui,next(iter(rows(ui))))
            wait(lambda:text_(ui,'BEYOND_HEAD_OLD') and text_(ui,'BEYOND_HEAD_NEW'),'comparison truncated beyond 8 KiB or not drawn')
            key(ui,'Escape');wait(lambda:not node(ui,'history-sidebar'),'Escape did not return');assert doc.read_text()==new
            # True viewport, not just presence of row keys: add enough real captures to overflow it.
            for n in range(14):
                tab=next(x for x in ui.tree() if x.get('role')=='tab' and x.get('label')=='Architecture.md')
                ui.rpc('input',{'events':[dict(t=0,type='tap',button='secondary',key=tab['key'])]})
                tap(ui,'tab-create-snapshot');replace(ui,'history-snapshot-name',f'Scroll proof {n:02d}')
                tap(ui,'history-create-apply');wait(lambda:not node(ui,'history-snapshot-name'),'snapshot receipt not durable')
            tap(ui,'tab-local-history');wait(lambda:node(ui,'history-timeline-rows') and rows(ui),'virtual row stack missing')
            viewport=node(ui,'history-timeline')['rect'];x,y,w,h=viewport
            def visible_ids():
                return {k for k,i in rows(ui).items() if i['rect'][1]+i['rect'][3]>y+1 and i['rect'][1]<y+h-1}
            start=visible_ids();assert start
            for _ in range(5):
                ui.rpc('input',{'events':[dict(t=0,type='wheel',x=x+w/2,y=y+h/2,dy=-450,precise=True)]})
            end=wait(lambda:(v if (v:=visible_ids()) and v!=start and v-start else None),'scroll viewport did not expose older real rows')
            assert hashfile(doc)==hashlib.sha256(new.encode()).hexdigest()
            metrics['timeline_visible_before']=sorted(start);metrics['timeline_visible_after']=sorted(end)

        (out/'comparison.json').write_text(json.dumps({'stage':'H3 comparison only (not completed mockups)','binary_sha256':hashfile(exe),'geometry':metrics,'source_unchanged':True,'full_versions_not_8KiB_heads':True,'manual_design_review_and_restore_undo':'pending'},indent=2))
if __name__=='__main__':main()
