#!/usr/bin/env python3
"""Exercise native per-fence wrapping across real windowed Markdown remounts and Find."""
import argparse, hashlib, json, runpy
from pathlib import Path
h=runpy.run_path(str(Path(__file__).with_name('verify-code-wrap.py')))
Inspector,state,eventually,visible_text,expanded,command,type_text,snap,action,frame,choose_dark=(h[k] for k in ('Inspector','state','eventually','visible_text','expanded','command','type_text','snap','action','frame','choose_dark'))
TAIL='windowed-tail-wrap-例'
HEAD='initial-frame-marker-甲'

def find(ui, phrase):
    command(ui,'f');eventually(lambda:state(ui,'find'),'Find input missing');type_text(ui,phrase);eventually(lambda:state(ui,'next'),'Find next missing');ui.tap('next')

def check(binary,root,theme):
    note=root/'windowed-code-wrap.md'
    src=f'# Start marker\n\n```text\n{HEAD}\n```\n\n'
    src+=''.join(f'## Heading {i}\n\n'+'body '.ljust(200,'x')+'\n\n' for i in range(475))
    src+=f'```rust\n  {TAIL} '+('long_token_'+('z'*50))*15+'\n\n  final code line\n```\n\nAfter code.\n'
    note.write_text(src,encoding='utf-8');digest=hashlib.sha256(note.read_bytes()).hexdigest()
    with Inspector(binary,root/'ui',[note],watching=False,size=(900,800),theme=theme,duration=150) as ui:
        ui.rpc('hello',timeout=45);eventually(lambda:state(ui,'vblocks'),'document not windowed',timeout=45)
        if theme=='dark': choose_dark(ui)
        action(ui,'wrap-code-1-0','Wrap');assert state(ui,'wrap-code-1-1') is None
        find(ui,TAIL);eventually(lambda:visible_text(ui,TAIL),'Find not at tail',timeout=45);action(ui,'wrap-code-1-1','Wrap');ui.tap('close-find')
        k='wrap-code-1-1';f='copy-frame-code-1-1';before=frame(ui,f)['rect'];assert state(ui,'wrap-code-1-0') is None
        ui.tap(k);action(ui,k,'Scroll')
        wrapped=eventually(lambda:(n:=state(ui,f)) and n['rect'][3]>before[3]+15 and n['rect'],'tail geometry did not wrap')
        after=snap(ui,'tail-wrapped.png',theme);expanded(ui,'fold-code-1-1',True)
        find(ui,HEAD);eventually(lambda:visible_text(ui,HEAD),'Find not at head',timeout=45);action(ui,'wrap-code-1-0','Wrap');assert state(ui,k) is None;ui.tap('close-find')
        find(ui,TAIL);eventually(lambda:visible_text(ui,TAIL),'Find not back at tail',timeout=45);action(ui,k,'Scroll');ui.tap('close-find')
        revived=frame(ui,f)['rect'];assert revived[3]>before[3]+15,'wrapped state lost when remounted'
        # Relayout through actual viewport width change induced by native Split.
        ui.tap('mode-split');action(ui,k,'Scroll');ui.tap('mode-preview');action(ui,k,'Scroll')
        # Split-to-preview may relocate the virtual viewport; explicitly navigate to the
        # real Find hit again instead of tapping a mounted but offscreen control.
        find(ui,TAIL);eventually(lambda:visible_text(ui,TAIL),'tail not readable after mode transition',timeout=45);ui.tap('close-find');action(ui,k,'Scroll')
        ui.tap(k);action(ui,k,'Wrap');eventually(lambda:(n:=state(ui,f)) and abs(n['rect'][3]-before[3])<2,'tail scroll restored wrong height')
        plain=snap(ui,'tail-horizontal.png',theme);assert plain!=after
        assert hashlib.sha256(note.read_bytes()).hexdigest()==digest
    return dict(passed=True,theme=theme,initially_unmounted=True,find_remount_retains_wrap=True,native_split_relayout=True,before_height=before[3],wrapped_height=wrapped[3],remounted_height=revived[3],wrapped_rgba_sha256=after,horizontal_rgba_sha256=plain,source_sha256=digest)

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--binary',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--theme',choices=['light','dark'],default='light');a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False);r=check(a.binary.resolve(),a.out,a.theme);(a.out/'summary.json').write_text(json.dumps(r,indent=2)+'\n');print(json.dumps(r,indent=2))
