#!/usr/bin/env python3
"""Actual history UI: local wall-clock, latest duplicate suppression, named snapshot retention."""
import argparse, datetime, hashlib, json, os, re, runpy, time
from pathlib import Path
from zoneinfo import ZoneInfo
h=runpy.run_path(str(Path(__file__).with_name('verify-history-compare.py')))
Inspector=h['inspector'].Inspector;wait,key,node,tap,replace,rows,text_=(h[k] for k in ('wait','key','node','tap','replace','rows','text_'))
A='First original line 甲\n'; B='Different saved line 乙\n'; NAMED='Keep named current checkpoint';ZONE=ZoneInfo('America/New_York')

def snapshot(ui, name):
    ui.rpc('wait',{'idle':True,'timeout':12},timeout=16)
    p=ui.folder/name;ui.rpc('snap',{'path':str(p)});return hashlib.sha256(p.read_bytes()).hexdigest()

def run(exe,out,red):
    assert os.getenv('TZ')=='America/New_York', 'set process TZ explicitly for reproducible local-time test'
    out.mkdir(parents=True);doc=out/'history.md';doc.write_text(A,encoding='utf-8');start=time.time()
    with Inspector(exe,out/'host',[doc],autosave=True,size=(1024,780),scale=1) as ui:
        ui.rpc('hello',timeout=45);tap(ui,'mode-editor')
        for txt in (B,A):
            replace(ui,'input',txt);wait(lambda:doc.read_text()==txt,'actual autosave not durable')
            # Explicit Save creates a meaningful checkpoint; cadence has its own
            # real-time tests and must not turn every autosave into a revision.
            key(ui,'s',cmd=True)
        tab=next(n for n in ui.tree() if n.get('role')=='tab' and n.get('label')==doc.name)
        ui.rpc('input',{'events':[dict(t=0,type='tap',button='secondary',key=tab['key'])]})
        tap(ui,'tab-create-snapshot');replace(ui,'history-snapshot-name',NAMED);tap(ui,'history-create-apply')
        wait(lambda:not node(ui,'history-snapshot-name'),'named capture dialog still open')
        tap(ui,'tab-local-history');wait(lambda:text_(ui,NAMED) and text_(ui,'Original on disk') and len(rows(ui)) >= 3,'actual history rows not present')
        wait(lambda:any(re.fullmatch(r'\d+ changes?',n.get('text') or '') for n in ui.tree()) and not text_(ui,'Comparing versions'),'history comparison not settled');ui.rpc('wait',{'idle':True,'timeout':12},timeout=16)
        before=rows(ui);tree=ui.tree(); clock=[n.get('text') for n in tree if re.fullmatch(r'\d\d:\d\d:\d\d(?: UTC)?',n.get('text') or '')]
        days=[n.get('text') for n in tree if re.fullmatch(r'\d\d [A-Za-z]{3} \d{4}(?: UTC)?',n.get('text') or '')]
        assert clock and days,(clock,days)
        if red:
            assert len(before)==4,('expected raw current duplicate in old baseline',before)
            assert all(c.endswith(' UTC') for c in clock),clock
            assert text_(ui,'0 changes'), 'old default did not actually compare equal current content'
        else:
            assert len(before)==3,('only one latest redundant automatic row should be hidden',before)
            assert not any(c.endswith('UTC') for c in clock),clock
            now=time.time(); expected_clock={datetime.datetime.fromtimestamp(x,ZONE).strftime('%H:%M:%S') for x in range(int(start)-2,int(now)+3)}
            expected_day={datetime.datetime.fromtimestamp(x,ZONE).strftime('%d %b %Y') for x in (int(start)-2,int(now)+2)}
            assert set(clock)<=expected_clock and set(days)<=expected_day,(clock,days,expected_day)
            assert any(re.fullmatch(r'[1-9]\d* changes?',n.get('text') or '') for n in ui.tree()), 'default should compare genuine different older save'
            # The intentionally named same-content checkpoint is still searchable, not physically removed.
            replace(ui,'history-search',NAMED);wait(lambda:len(rows(ui))==1 and text_(ui,NAMED),'named equal version lost')
            tap(ui,next(iter(rows(ui))));wait(lambda:text_(ui,'0 changes'),'named equal comparison not available')
            tap(ui,'history-search');key(ui,'a',cmd=True);key(ui,'Backspace');wait(lambda:len(rows(ui))==3,'clearing search lost historical versions')
        png=snapshot(ui,'history-current-filter.png');assert doc.read_text()==A
        return {'expected_red':red,'rows_initial':len(before),'clock':clock,'local_days':days,'png_sha256':png,'source_sha256':hashlib.sha256(doc.read_bytes()).hexdigest()}

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--binary',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--red',action='store_true');a=p.parse_args();r=run(a.binary.resolve(),a.out,a.red);(a.out/'summary.json').write_text(json.dumps(r,indent=2)+'\n');print(json.dumps(r,indent=2))
