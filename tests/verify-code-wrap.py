#!/usr/bin/env python3
"""Native Rune GPU replay for independent per-code-block wrapping; private fixture only."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy

helpers = runpy.run_path(str(Path(__file__).with_name('verify-code-fold.py')))
Inspector, state, eventually, visible_text, expanded, command, type_text, paste_and_verify = (
    helpers[n] for n in ('Inspector','state','eventually','visible_text','expanded','command','type_text','paste_and_verify'))

FIRST='long-wrap-needle-例'
SECOND='neighbor-code-remains-scroll'
OTHER='another-document-code'

def action(ui, key, text):
    return eventually(lambda: (n:=state(ui,key)) and n.get('role')=='button' and (n.get('label')==text or n.get('text')==text) and n,
                      f'{key} did not expose action {text}')

def frame(ui, key):
    return eventually(lambda: (n:=state(ui,key)) and n['rect'][2]>0 and n['rect'][3]>0 and n, f'{key} missing')

def choose_dark(ui):
    ui.tap("more"); ui.tap("settings")
    eventually(lambda:state(ui,"settings-dark"),"Appearance Settings not mounted")
    ui.tap("settings-dark");ui.tap("settings-back")
    eventually(lambda:state(ui,"workspace-top-bar"),"dark workspace not mounted")
    ui.rpc("wait",{"idle":True,"timeout":12},timeout=16)

def snap(ui, name, theme=None):
    from PIL import Image
    path=ui.folder/name
    ui.rpc('snap', {'path':str(path)})
    with Image.open(path) as pic:
        rgba=pic.convert('RGBA')
        assert rgba.width>0 and rgba.height>0 and rgba.getbbox()
        if theme:
            # Right-edge blank workspace pixels, sampled at actual decoded framebuffer size.
            colors=[max(rgba.getpixel((int(rgba.width*x),int(rgba.height*y)))[:3]) for x in (.94,.96,.98) for y in (.40,.55,.70,.85,.94)]
            colors.sort();mid=colors[len(colors)//2]
            assert (mid<100 if theme=="dark" else mid>150), ("actual theme pixels mismatch",theme,mid)
        return hashlib.sha256(rgba.tobytes()).hexdigest()

def check(binary, root, red, size, theme):
    root.mkdir(parents=True)
    note=root/'Code-wrap.md'; other=root/'Other.md'
    payload=f'    {FIRST} ' + 'long_word_0123456789 '*30 + '\r\n\tlast line\r\n'
    data=(f'# Code wrap workspace\r\n\r\n```rust\r\n{payload}```\r\n\r\n```txt\r\n{SECOND} ' + 'another_word '*20 + '\r\n```\r\n\r\n```diff\r\n+unchanged-diff\r\n```\r\n').encode()
    note.write_bytes(data);other.write_text(f'```text\n{OTHER}\n```\n')
    with Inspector(binary,root/'ui',[note,other],watching=False,size=size,theme=theme) as ui:
        ui.rpc('hello',timeout=45)
        ui.tap('select-1')
        if theme=='dark': choose_dark(ui)
        eventually(lambda: visible_text(ui,FIRST), 'first code not readable', timeout=45)
        eventually(lambda: visible_text(ui,SECOND), 'second code not readable')
        expanded(ui,'fold-code-1-0',True)
        first='copy-frame-code-1-0'; second='copy-frame-code-1-1'; k='wrap-code-1-0'; k2='wrap-code-1-1'
        before1=frame(ui,first)['rect'];before2=frame(ui,second)['rect']
        before=snap(ui,'before.png',theme)
        if red:
            assert state(ui,k) is None and state(ui,k2) is None, 'released baseline already supports wrap'
            assert note.read_bytes()==data
            return {'expected_red':True,'actual_code_and_fold_visible':True,'before_frame_height':before1[3]}
        action(ui,k,'Wrap');action(ui,k2,'Wrap')
        assert state(ui,'wrap-diff-1-0') is None
        ui.tap(k);action(ui,k,'Scroll')
        after1=eventually(lambda: (n:=state(ui,first)) and n['rect'][3]>before1[3]+20 and n['rect'], 'wrap did not actually increase rendered height')
        assert abs(after1[1]-before1[1])<2, 'header anchor moved'
        after2=frame(ui,second)['rect'];assert abs(after2[3]-before2[3])<2,'neighbor block changed height'
        action(ui,k2,'Wrap');after=snap(ui,'wrapped.png',theme);assert before!=after
        # Fold and unfold independently; wrap state must survive; copy exact original code body.
        ui.tap('fold-code-1-0');expanded(ui,'fold-code-1-0',False);action(ui,k,'Scroll')
        ui.tap('copy-code-1-0');eventually(lambda:(n:=state(ui,'copy-code-1-0')) and n.get('label')=='Copied','copy not acknowledged')
        paste_and_verify(ui,payload)
        ui.tap('select-2');eventually(lambda:visible_text(ui,OTHER),'neighbor tab not displayed');action(ui,'wrap-code-2-0','Wrap')
        ui.tap('select-1');expanded(ui,'fold-code-1-0',False);action(ui,k,'Scroll')
        ui.tap('fold-code-1-0');expanded(ui,'fold-code-1-0',True)
        action(ui,k,'Scroll');ui.tap(k);action(ui,k,'Wrap')
        eventually(lambda: (n:=state(ui,first)) and abs(n['rect'][3]-before1[3])<2,'horizontal scroll did not restore original height')
        # same-content Split/Preview retags presentation state without leaking to different blocks.
        ui.tap(k);action(ui,k,'Scroll');ui.tap('mode-split');action(ui,k,'Scroll');ui.tap('mode-preview');action(ui,k,'Scroll')
        assert note.read_bytes()==data and other.read_text()==f'```text\n{OTHER}\n```\n','source file unexpectedly changed'
        return {'passed':True,'before_height':before1[3],'wrapped_height':after1[3], 'neighbor_height':after2[3], 'before_rgba_sha256':before,'wrapped_rgba_sha256':after,'same_document_mode_retention':True,'fold_copy_and_tab_isolation':True,'source_bytes_unchanged':True}

if __name__=='__main__':
    ap=argparse.ArgumentParser(description=__doc__);ap.add_argument('--binary',type=Path,required=True);ap.add_argument('--out',type=Path,required=True);ap.add_argument('--red',action='store_true');ap.add_argument('--theme',choices=['light','dark'],default='light');ap.add_argument('--width',type=int,default=1024);ap.add_argument('--height',type=int,default=900);a=ap.parse_args();a.out.mkdir(parents=True,exist_ok=False)
    r=check(a.binary.resolve(),a.out/'case',a.red,(a.width,a.height),a.theme)
    (a.out/'summary.json').write_text(json.dumps(r,indent=2)+'\n');print(json.dumps(r,indent=2))
