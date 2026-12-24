#!/usr/bin/env python3
"""App-only: live UI snapshots -> real tab context Rename -> clean exit/reopen with a reused path."""
import argparse, importlib.util, json, pathlib, tempfile, time
ROOT=pathlib.Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location("nomder_watch_inspector",ROOT/'tests/verify-file-watch.py')
tools=importlib.util.module_from_spec(spec);spec.loader.exec_module(tools)
P=pathlib.Path
def await_(fn,why,timeout=12):
    until=time.monotonic()+timeout
    while time.monotonic()<until:
        answer=fn()
        if answer:return answer
        time.sleep(.075)
    raise AssertionError(why)
def input_(ui,**event):
    ui.rpc("input",{"events":[dict(t=0,**event)]})
def visible(ui,key):
    return next((n for n in ui.tree() if n.get('key')==key and n.get('opacity',1)>0.1),None)
def tap(ui,key):
    await_(lambda:visible(ui,key),'missing real UI control '+key)
    ui.tap(key)
def key(ui,name,**mods):input_(ui,type='key',name=name,**mods)
def replace(ui,field,text):
    tap(ui,field);key(ui,'a',cmd=True);input_(ui,type='type',text=text)
def tab(ui,name):
    return await_(lambda:next((n for n in ui.tree() if n.get('role')=='tab' and n.get('label')==name and n.get('key')),None),'missing tab '+name)
def rename(ui,name,target=None):
    item=tab(ui,name);input_(ui,type='tap',button='secondary',key=item['key']);tap(ui,'tab-rename')
    await_(lambda:visible(ui,'rename-filename'),'missing real Rename prompt')
    if target is None:key(ui,'Escape')
    else:replace(ui,'rename-filename',target);tap(ui,'rename-apply')
def ids(ui):
    return {n['key'][len('history-item-'):] for n in ui.tree() if (n.get('key') or '').startswith('history-item-')}
def history_rows(ui,nav,timeout=10):
    if nav=='tab-local-history':
        if visible(ui,'mode-history'):tap(ui,'mode-history') # historical binary
        else:
            import re
            active_ids={m.group(1) for n in ui.tree() if (m:=re.match(r"^(?:editor-scroll|scroll|continuous-scroll)-(\d+)(?:-\d+)?$",n.get("key") or ""))}
            assert len(active_ids)==1,("active document not found",active_ids)
            input_(ui,type='tap',button='secondary',key='select-'+next(iter(active_ids)))
            tap(ui,'tab-local-history')
    else:tap(ui,nav)
    await_(lambda:visible(ui,'history-sidebar'),'no actual history route')
    # Explicit loaded/empty states avoid treating a still-loading timeline as empty.
    return await_(lambda: ('ready',ids(ui)) if ids(ui) or any(n.get('text')=='No matching versions' for n in ui.tree()) else None,'timeline never became ready',timeout)[1]
def leave(ui):tap(ui,'history-back');await_(lambda:not visible(ui,'history-sidebar'),'return to editor failed')
def exit_app(ui):
    tap(ui,'more');await_(lambda:visible(ui,'exit'),'Exit Nomder is unavailable')
    try:ui.tap('exit')
    except (RuntimeError,AssertionError,BrokenPipeError):
        if ui.proc.poll() not in (None,0):raise
    assert ui.proc.wait(timeout=10)==0,'normal Exit did not complete'
def write_autosaved(ui,path,body):
    tap(ui,'mode-editor');replace(ui,'input',body)
    await_(lambda:path.read_bytes()==body.encode(),'autosave did not persist source')
    key(ui,'s',cmd=True) # Explicit checkpoint for the rename identity proof.
def main():
    q=argparse.ArgumentParser(description=__doc__);q.add_argument('--binary',required=True,type=P)
    q.add_argument('--history-key',default='tab-local-history',help='actual History tab context command')
    q.add_argument('--evidence',type=P,required=True);args=q.parse_args()
    exe=args.binary.resolve();nav=args.history_key;events=[]
    with tempfile.TemporaryDirectory(prefix='nomder-real-history-rename-') as t:
        tmp=P(t);state=tmp/'state';state.mkdir();a=tmp/'A.md';b=tmp/'B.md';occupied=tmp/'Taken.md'
        a.write_text('# Seed\n');occupied.write_bytes(b'never overwrite');contents=['# Stored revision one\n','# Stored revision two\n']
        with tools.Inspector(exe,tmp/'first',[a],state=state,autosave=True,size=(1720,1020)) as ui:
            ids0=history_rows(ui,nav);leave(ui);prior=ids0.copy();proof=[]
            for body in contents:
                write_autosaved(ui,a,body)
                def new_snapshot():
                    seen=history_rows(ui,nav);leave(ui);return seen if seen-prior else None
                seen=await_(new_snapshot,'explicit save did not create a distinct UI snapshot')
                proof.append(sorted(seen-prior));prior=seen
            rename(ui,'A.md');assert a.is_file() and not b.exists()
            assert history_rows(ui,nav)==prior;leave(ui);events.append('cancel preserves identity')
            rename(ui,'A.md',occupied.name)
            await_(lambda:visible(ui,'rename-filename'),'failed rename incorrectly closed its prompt')
            key(ui,'Escape');assert a.read_bytes()==contents[-1].encode() and occupied.read_bytes()==b'never overwrite'
            assert history_rows(ui,nav)==prior;leave(ui);events.append('failed rename preserves source and timeline')
            rename(ui,'A.md','B.md');tab(ui,'B.md');assert not a.exists() and b.read_bytes()==contents[-1].encode()
            assert history_rows(ui,nav)==prior;leave(ui);exit_app(ui)
        with tools.Inspector(exe,tmp/'restart',[],state=state,autosave=True,size=(1720,1020)) as ui:
            tab(ui,'B.md');reopened=history_rows(ui,nav);assert reopened==prior,(reopened,prior)
            for cohort in proof:
                for id_ in cohort:
                    tap(ui,'history-item-'+id_);await_(lambda:visible(ui,'history-native-diff'),'selected snapshot did not render the native diff')
            leave(ui);exit_app(ui);events.append('both saved IDs remained visible and readable after normal restart')
        a.write_bytes(b'# Unrelated new A\n')
        with tools.Inspector(exe,tmp/'new-a',[a],state=state,autosave=True,size=(1720,1020)) as ui:
            tab(ui,'A.md');new=history_rows(ui,nav)
            assert not (new & prior),'unrelated new A inherited snapshots from renamed B'
            assert a.read_bytes()==b'# Unrelated new A\n' and b.read_bytes()==contents[-1].encode()
            leave(ui);exit_app(ui);events.append('reused old path has no snapshots from B')
    args.evidence.write_text(json.dumps({'result':'PASS','events':events,'captured_snapshot_ids':proof},indent=2)+'\n')
if __name__=='__main__':main()
