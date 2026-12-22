#!/usr/bin/env python3
"""Record a genuine Rune framebuffer and geometry against the approved concept. No simulated image fallback."""
import argparse, hashlib, json, os, pathlib, subprocess, tempfile
from PIL import Image
P=pathlib.Path
W,H=1720,1020
CROP=(54,97,W,H)
def digest(p): return hashlib.sha256(P(p).read_bytes()).hexdigest()
def capture(exe,path,state,size,stem,script=None):
    t=stem.with_suffix('.json'); f=stem.with_suffix('.png')
    args=[str(exe)]+([str(path)] if path else [])+['--theme','light','--size','%dx%d'%size,'--snap',str(f),'--tree',str(t),'--at','2.0']
    if script: args+=['--script',str(script)]
    subprocess.run(args,env=dict(os.environ,NOMDER_STATE_DIR=str(state)),check=True,timeout=90)
    nodes=json.loads(t.read_text()); nodes=nodes.get('elements',[]) if isinstance(nodes,dict) else nodes
    assert len(nodes)>5, 'missing real Rune elements'
    im=Image.open(f).convert('RGB');assert im.size==size,(im.size,size)
    return im,nodes
def pair(expected,actual,stem):
    assert expected.size==actual.size
    w,h=actual.size; side=Image.new('RGB',(w*2,h)); side.paste(expected);side.paste(actual,(w,0))
    side.save(str(stem)+'-side-by-side.png');Image.blend(expected,actual,.5).save(str(stem)+'-overlay.png')
def geom(nodes,im,offset,*,completed=True):
    items={n['key']:n for n in nodes if n.get('key')}
    def box(k):
        assert k in items,'missing '+k
        return items[k]['rect']
    x,y=offset
    for k in ('history-search','history-timeline','history-previous','history-next','history-restore','history-back','history-left-heading','history-right-heading','history-status'):box(k)
    sx,sy,sw,sh=box('history-sidebar');assert abs(sx-x)<12 and abs(sy-y)<12 and abs(sw-302)<18,(sx,sy,sw)
    lx,ly,lw,lh=box('history-left-heading');rx,ry,rw,rh=box('history-right-heading')
    assert abs(ly-ry)<3 and abs(lw-rw)<16 and abs(rx-lx-lw)<12,(lx,ly,lw,rx,ry,rw)
    assert abs(box('history-comparison-toolbar')[3]-62)<12;assert abs(box('history-status')[3]-38)<10
    assert sum(k.startswith('history-item-') for k in items)>=3,'not enough actual timeline rows'
    if completed: assert sum(k.startswith('history-hunk-') for k in items)>=1,'no mapped change action visible'
    dx,dy,dw,dh=box('history-native-diff-frame');region=im.crop((int(dx),int(dy),int(dx+dw),int(dy+dh)))
    # Require sizeable tinted blocks inside the diff, not the color of a legend. Real total depends on GPU.
    colors=region.getcolors(maxcolors=region.width*region.height); assert colors
    red=sum(n for n,(r,g,b) in colors if r>165 and r-g>=8 and r-b>=5)
    green=sum(n for n,(r,g,b) in colors if g>155 and g-r>=6 and g-b>=2)
    assert min(red,green)>300,(red,green)
    return {'sidebar':box('history-sidebar'),'headings':[box('history-left-heading'),box('history-right-heading')],'tinted_pixels':[red,green]}
def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--scope',choices=['fixture','app'],required=True)
    for opt in ('binary','history-reference','out'):p.add_argument('--'+opt,type=P,required=True)
    for opt in ('editor-reference','seed-script','editor-script','history-script'):p.add_argument('--'+opt,type=P)
    a=p.parse_args(); references=[a.history_reference];out=a.out.resolve();out.mkdir(parents=True,exist_ok=False)
    exe=a.binary.resolve();ref=Image.open(a.history_reference).convert('RGB');assert ref.size==(W,H)
    with tempfile.TemporaryDirectory(prefix='nomder-history-visual-') as t:
        home=P(t);state=home/'state';state.mkdir();doc=None;size=(1666,923);offset=(0,0)
        if a.scope=='app':
            assert all([a.editor_reference,a.seed_script,a.editor_script,a.history_script]),'two references and real interaction scripts required'
            references.append(a.editor_reference);doc=home/'Architecture.md';doc.write_bytes((P(__file__).resolve().parents[1]/'tests/history-before.md').read_bytes())
            size=(W,H);offset=CROP[:2]
            capture(exe,doc,state,size,out/'seed',a.seed_script)
            editor,editor_nodes=capture(exe,doc,state,size,out/'editor',a.editor_script)
            assert any(n.get('key') and 'editor' in n['key'] for n in editor_nodes),'not a real editor capture'
            assert not any(n.get('key')=='history-sidebar' for n in editor_nodes),'editor screenshot is history route'
            pair(Image.open(a.editor_reference).convert('RGB'),editor,out/'editor')
            source=digest(doc)
        else:ref=ref.crop(CROP)
        actual,nodes=capture(exe,doc,state,size,out/'history',a.history_script)
        metrics=geom(nodes,actual,offset);pair(ref,actual,out/'history')
        if doc is not None: assert digest(doc)==source,'browsing history modified the original'
        record={'scope':a.scope,'binary_sha256':digest(exe),'reference_sha256':[digest(f) for f in references],'geometry':metrics,
                'remaining':'Manual side-by-side review and product restore/Undo/rename replay required. Fixture never proves App integration.'}
        (out/'review.json').write_text(json.dumps(record,indent=2)+'\n')
if __name__=='__main__':main()
