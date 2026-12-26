#!/usr/bin/env python3
"""Exercise real change arrows, confirmation, Undo/Redo and guarded disk snapshots.
Only synthetic documents and fresh per-scenario profiles are used.
"""
import argparse, hashlib, importlib.util, json, os, tempfile
from pathlib import Path
here=Path(__file__).resolve().parent
sp=importlib.util.spec_from_file_location("whole",here/"verify-history-whole-restore.py")
w=importlib.util.module_from_spec(sp);sp.loader.exec_module(w)
c=w.c
BOM=b"\xef\xbb\xbf"
def digest(data):return hashlib.sha256(data).hexdigest()
def replace_fixture(doc, replacement):
    # Windows can deny replacement over the open History handle. Move the
    # synthetic file aside first and verify a distinct file at the same path.
    original = doc.stat()
    if os.name == "nt":
        doc.rename(doc.with_name("displaced.md"))
        replacement.rename(doc)
    else:
        os.replace(replacement, doc)
    assert not os.path.samestat(original, doc.stat()), "external replacement did not change file identity"

def start(binary,root,run,doc,autosave=False):
    return c.inspector.Inspector(binary,root/run,[doc],state=root/"profile",autosave=autosave,watching=False,size=(1720,1020))
def seed(binary,root,old):
    root.mkdir();(root/"profile").mkdir();doc=root/"Draft.md";doc.write_bytes(old)
    with start(binary,root,"seed",doc) as ui:
        tab=c.wait(lambda:next((n for n in ui.tree() if n.get("role")=="tab" and n.get("label")==doc.name),None),"source tab")
        ui.rpc("input",{"events":[dict(t=0,type="tap",button="secondary",key=tab["key"])]})
        c.tap(ui,"tab-create-snapshot");c.replace(ui,"history-snapshot-name","Original for hunk proof")
        c.tap(ui,"history-create-apply");c.wait(lambda:not c.node(ui,"history-snapshot-name"),"snapshot not stored")
        assert doc.read_bytes()==old;w.normal_exit(ui)
    return doc
def choose(ui):
    c.tap(ui,"tab-local-history");c.wait(lambda:c.rows(ui),"empty timeline");c.replace(ui,"history-search","Original for hunk proof")
    c.wait(lambda:len(c.rows(ui))==1 and c.text_(ui,"Original for hunk proof"),"not the named version")
    c.tap(ui,next(iter(c.rows(ui))))
    c.wait(lambda:c.node(ui,"history-native-diff") and not c.text_(ui,"Comparing versions"),"native old/current diff not mounted")
def arrows(ui):
    return {n['key']:n for n in ui.tree() if (n.get("key")or "").startswith("history-hunk-")}
def show(ui,idx):
    c.tap(ui,"history-hunk-"+str(idx))
    c.wait(lambda:c.node(ui,"history-restore-confirm") and c.text_(ui,"Change "+str(idx)+":") and c.text_(ui,"Other lines stay unchanged"),"specific change confirmation")
def apply(ui):
    c.tap(ui,"history-restore-confirm")
    c.wait(lambda:not c.node(ui,"history-sidebar") and c.node(ui,"input"),"one change did not return to editor")
def cmd(ui,key,shift=False):c.key(ui,key,cmd=True,ctrl=True,shift=shift)
def save_equals(ui,doc,expect):
    cmd(ui,"s");c.wait(lambda:doc.read_bytes()==expect,"explicit Save produced wrong raw bytes")
def safe_body(root,raw):
    # files are produced by the REAL application; read only our private synthetic test profile.
    return any(p.read_bytes()==raw for p in (root/'profile'/'history-v1').glob('revision-*.md'))
def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",required=True,type=Path);p.add_argument("--out",required=True,type=Path);a=p.parse_args()
    exe=a.binary.resolve();out=a.out.resolve();out.mkdir(parents=True,exist_ok=False)
    checks=[]
    with tempfile.TemporaryDirectory(prefix="nomder-hunk-actual-") as tmp:
        base=Path(tmp)
        old="head\r\n旧甲😀\r\nrepeat\r\n同一行\r\nrepeat\r\n旧乙"
        working="head\r\n新甲😀\r\nrepeat\r\n同一行\r\nrepeat\r\n新乙"
        expected=working.replace("新乙","旧乙");d=base/"groups";doc=seed(exe,d,BOM+old.encode());doc.write_bytes(BOM+working.encode())
        with start(exe,d,"run",doc) as ui:
            choose(ui);act=c.wait(lambda:(r if len(r:=arrows(ui))==2 else None),"expected two real source groups")
            assert set(act)=={"history-hunk-1","history-hunk-2"} and c.text_(ui,"2 changes")
            boundary=c.node(ui,"history-right-heading")["rect"][0]
            for name,node in act.items():
                x,y,width,height=node['rect']
                assert width>12 and height>12 and abs(x+width/2-boundary)<46,(name,node['rect'],boundary)
                assert "Restore Change" in (node.get('label')or ''),(name,node.get('label'))
            c.paint(ui,out,"hunks")
            show(ui,1);c.tap(ui,"history-restore-cancel");c.wait(lambda:not c.node(ui,"history-restore-confirm"),"cancel")
            assert doc.read_bytes()==BOM+working.encode()
            show(ui,2);apply(ui)
            assert doc.read_bytes()==BOM+working.encode(),"restore bypassed manual Save"
            save_equals(ui,doc,BOM+expected.encode())
            cmd(ui,"z");save_equals(ui,doc,BOM+working.encode());cmd(ui,"z",True);save_equals(ui,doc,BOM+expected.encode())
            assert safe_body(d,BOM+working.encode())
            w.normal_exit(ui)
            checks.append({"case":"two groups in one underlying native hunk; cancel first, select second; exact CRLF/BOM/Unicode/no-final-LF; Undo/Redo","sha256":digest(BOM+expected.encode())})
        d=base/"one-sided";old="top\nreturn this\nanchor\nkeep\nlast";dirty="top\nanchor\nkeep\nremove this\nlast";expected="top\nreturn this\nanchor\nkeep\nremove this\nlast"
        doc=seed(exe,d,old.encode())
        with start(exe,d,"dirty",doc) as ui:
            c.tap(ui,"mode-editor");c.replace(ui,"input",dirty);choose(ui)
            c.wait(lambda:len(arrows(ui))==2,"pure deletion and pure insertion did not get separate controls")
            show(ui,1);apply(ui);assert safe_body(d,dirty.encode()),"pre-restore protected disk instead of DIRTY editor"
            assert doc.read_bytes()==old.encode();save_equals(ui,doc,expected.encode())
            cmd(ui,"z");save_equals(ui,doc,dirty.encode())
            choose(ui);show(ui,2);apply(ui);save_equals(ui,doc,"top\nanchor\nkeep\nlast".encode())
            w.normal_exit(ui);checks.append({"case":"pure old-only and new-only changes in dirty working copy; disjoint bytes and exact protection"})
        d=base/"ambiguous";doc=seed(exe,d,b"unchanged\r\nold\r\n");doc.write_bytes(b"unchanged\nnew\n")
        with start(exe,d,"unsupported",doc) as ui:
            choose(ui);c.wait(lambda:c.node(ui,"history-no-partial"),"unmapped line endings are not explained")
            assert not arrows(ui),"unsafe action for unverifiable mapping"
            c.tap(ui,"history-restore");c.wait(lambda:c.node(ui,"history-restore-confirm"),"whole-version fallback missing")
            c.tap(ui,"history-restore-cancel");assert doc.read_bytes()==b"unchanged\nnew\n";c.tap(ui,"history-back");w.normal_exit(ui)
            checks.append({"case":"unmapped EOL differences explicitly disable partial actions without disabling whole restore"})
        d=base/"race";doc=seed(exe,d,b"old\n");doc.write_bytes(b"new\n")
        with start(exe,d,"race",doc) as ui:
            choose(ui);show(ui,1);other=d/"outside.md";other.write_bytes(b"someone else\n");replace_fixture(doc,other)
            if c.node(ui,"history-restore-confirm"):
                try:c.tap(ui,"history-restore-confirm")
                except AssertionError as e:
                    if c.node(ui,"history-restore-confirm") or not any(msg in str(e) for msg in ("no element with key","no key history-restore-confirm")):raise
            c.wait(lambda:c.text_(ui,"Restore not applied")or c.text_(ui,"working copy changed"),"external swap not refused")
            assert doc.read_bytes()==b"someone else\n"
            assert not c.node(ui,"history-restore-confirm"),"stale consent remained actionable"
            c.wait(lambda:c.rows(ui),"refreshed timeline missing")
            # User must choose a new version after invalidation; automatic
            # comparison must not erase the stale-restore notice.
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            assert c.text_(ui,"Restore not applied")or c.text_(ui,"working copy changed"),"stale-restore notice vanished"
            c.tap(ui,next(iter(c.rows(ui))))
            c.wait(lambda:c.text_(ui,"someone else") and c.node(ui,"history-native-diff"),"fresh comparison did not use the external replacement")
            assert not c.node(ui,"history-restore-confirm")
            assert doc.read_bytes()==b"someone else\n";checks.append({"case":"confirmed change cannot overwrite external replacement; refusal persists until fresh version selection"})
    # Keep the legacy release report for the existing headless gate. The
    # window probe can also run on a development build.
    identity = "binary_sha256" if os.environ.get("NOMDER_TEST_WINDOW") == "1" else "release_sha256"
    (out/"checks.json").write_text(json.dumps({identity:c.hashfile(exe),"checks":checks},indent=2))
if __name__=="__main__":main()
