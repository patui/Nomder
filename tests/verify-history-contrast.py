#!/usr/bin/env python3
"""Check visible glyph contrast and the actual timeline selection in a genuine Rune frame."""
import argparse, collections, json, math, re
from pathlib import Path
from PIL import Image

def luminance(rgb):
    def component(v):
        v=v/255
        return v/12.92 if v<=.04045 else ((v+.055)/1.055)**2.4
    return sum(c*component(v) for c,v in zip((.2126,.7152,.0722),rgb))
def ratio(a,b):
    lo,hi=sorted((luminance(a),luminance(b)))
    return (hi+.05)/(lo+.05)
def check(png,tree,size):
    image=Image.open(png).convert('RGB')
    sx=image.width/size[0];sy=image.height/size[1]
    assert 0.5<=sx<=4 and abs(sx-sy)<.02,"invalid framebuffer/logical scale"
    obj=json.loads(Path(tree).read_text());nodes=obj if isinstance(obj,list) else obj['elements']
    # Examine actual text rectangles. Rune often gives them the full width of a column;
    # only use their text side, never an adjacent button/divider as proof of contrast.
    def rect(r,inset=0,width=None):
        x,y,w,h=r
        return (max(0,round((x+inset)*sx)),max(0,round((y+inset)*sy)),
                min(image.width,round((x+(min(w,width) if width is not None else w)-inset)*sx)),
                min(image.height,round((y+h-inset)*sy)))
    exact={'Local History','Compare versions','Current version','Side-by-side','Stored on this device','Saved locally'}
    required=set(exact)|{'timestamp','revision','day','changes','saved-status'}
    seen=set();results=[];failures=[];selected=None
    for n in nodes:
        t=n.get('text') or '';r=n.get('rect')
        if not r or r[2]<1 or r[3]<1 or n.get('opacity',1)<.8: continue
        target=t if t in exact else ('timestamp' if re.fullmatch(r'\d\d:\d\d:\d\d UTC',t) else
               'revision' if re.fullmatch(r'Revision \d+( · selected)?',t) else
               'day' if re.fullmatch(r'\d\d [A-Za-z]{3} \d{4} UTC',t) else
               'changes' if re.fullmatch(r'\d+ changes?',t) else '')
        if not target:continue
        if n.get('role') not in ('text',None):continue
        box=rect(r,width=min(235,max(48,len(t)*13+5)))
        if box[2]<=box[0] or box[3]<=box[1]:continue
        pixels=image.crop(box)
        counts=collections.Counter(pixels.getdata())
        background=counts.most_common(1)[0][0]
        # The highest-contrast N actual glyph pixels must repeat. Isolated pixels, antialiased
        # edges or text-like noise are not evidence of legible labels.
        need=max(8,round(8*sx*sy));total=0;ink=1
        for rgb,count in sorted(counts.items(),key=lambda pair:ratio(background,pair[0]),reverse=True):
            total+=count;ink=ratio(background,rgb)
            if total>=need:break
        seen.add(target)
        if target=='Saved locally' and r[1]>size[1]*.9:seen.add('saved-status')
        if t.endswith(' · selected'):selected=r
        results.append({'label':t,'at':[round(r[0]),round(r[1])],'contrast':round(ink,2),'background':background})
        if ink<4.5:failures.append(f'{t} @({r[0]:.0f},{r[1]:.0f}): {ink:.2f}:1')
    if required-seen: failures.append('missing labels: '+', '.join(sorted(required-seen)))
    if selected:
        x,y,w,h=selected;parent=next((n for n in nodes if str(n.get('key','')).startswith('history-item-') and n['rect'][1]<=y+h/2<n['rect'][1]+n['rect'][3]),None)
        if parent:
            x,y,w,h=parent['rect']
            rgb=image.getpixel((round((x+.9*w)*sx),round((y+.5*h)*sy)))
            if not (rgb[2]-rgb[0]>=18 and rgb[2]-rgb[1]>=8):
                failures.append('selection fill is not visually blue: '+str(rgb))
        else:failures.append('selected text without a timeline row')
    else:failures.append('selected revision has no non-colour label')
    return {'scale':sx,'threshold':4.5,'labels':results,'failures':failures}
def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--png',type=Path,required=True);p.add_argument('--tree',type=Path,required=True)
    p.add_argument('--json',type=Path);p.add_argument('--logical-size',default='1720x1020')
    a=p.parse_args();size=tuple(int(n) for n in a.logical_size.split('x'));assert len(size)==2
    result=check(a.png,a.tree,size)
    if a.json:a.json.write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n')
    if result['failures']:raise SystemExit('\n'.join(result['failures']))
    print(f"{len(result['labels'])} rendered labels passed 4.5:1; selected revision is blue and labelled.")
if __name__=='__main__':main()
