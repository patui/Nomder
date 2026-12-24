#!/usr/bin/env python3
"""Real executable clicks for whole-version restore. Uses private synthetic profiles only."""
import argparse, importlib.util, json, tempfile
from pathlib import Path
base=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("compare", base/"verify-history-compare.py")
c=importlib.util.module_from_spec(spec);spec.loader.exec_module(c)
def normal_exit(ui):
    c.tap(ui,"more")
    try:c.tap(ui,"exit")
    except (RuntimeError,AssertionError,BrokenPipeError):
        if ui.proc.poll() not in (None,0):raise
    assert ui.proc.wait(timeout=12)==0
def open_old(ui):
    c.tap(ui,"tab-local-history");c.wait(lambda:c.rows(ui),"no versions")
    c.replace(ui,"history-search","Original on disk")
    c.wait(lambda:c.rows(ui) and c.text_(ui,"Original on disk") and not c.text_(ui,"Searching"),"filtered timeline")
    old=min(c.rows(ui),key=lambda k:int(k.rsplit("-",1)[1]));c.tap(ui,old)
    c.wait(lambda:c.text_(ui,"First 中😀") and c.node(ui,"history-native-diff") and not c.text_(ui,"Comparing versions"),"comparison not ready")
    c.tap(ui,"history-restore");c.wait(lambda:c.node(ui,"history-restore-confirm"),"no real confirmation")
def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);a=p.parse_args()
    records=[]
    with tempfile.TemporaryDirectory(prefix="nomder-recover-whole-") as tmp:
        t=Path(tmp);state=t/"profile";state.mkdir();doc=t/"Draft.md"
        before="First 中😀\r\nSecond line";after="Working source\nlatest\n";dirty="Unsaved buffer 漢😀"
        bom=b"\xef\xbb\xbf"; doc.write_bytes(bom+before.encode())
        with c.inspector.Inspector(a.binary.resolve(),t/"capture",[doc],state=state,autosave=True,size=(1720,1020)) as ui:
            c.tap(ui,"mode-editor");c.replace(ui,"input",after)
            c.wait(lambda:doc.read_bytes()==bom+after.encode(),"seed autosave")
            c.tap(ui,"tab-local-history");c.wait(lambda:len(c.rows(ui))==1 and c.text_(ui,"Original on disk"),"original historical snapshot missing or current duplicate still shown")
            c.tap(ui,"history-back");normal_exit(ui)
        with c.inspector.Inspector(a.binary.resolve(),t/"manual",[doc],state=state,autosave=False,size=(1720,1020)) as ui:
            c.tap(ui,"mode-editor");c.replace(ui,"input",dirty);open_old(ui)
            c.tap(ui,"history-restore-cancel");c.wait(lambda:not c.node(ui,"history-restore-confirm"),"cancel did not return")
            assert doc.read_bytes()==bom+after.encode()
            c.tap(ui,"history-restore");c.tap(ui,"history-restore-confirm")
            c.wait(lambda:not c.node(ui,"history-sidebar") and c.node(ui,"input"),"restore did not apply")
            assert doc.read_bytes()==bom+after.encode(),"restore wrote source while autosave off"
            # Explicit Save observes the actual editor bytes, not the text of a success toast.
            c.key(ui,"s",cmd=True);c.wait(lambda:doc.read_bytes()==bom+before.encode(),"wrong raw bytes from original")
            c.key(ui,"z",cmd=True);c.key(ui,"s",cmd=True);c.wait(lambda:doc.read_bytes()==bom+dirty.encode(),"single Undo did not return unsaved text")
            c.key(ui,"z",cmd=True,shift=True);c.key(ui,"s",cmd=True);c.wait(lambda:doc.read_bytes()==bom+before.encode(),"single Redo did not restore")
            c.tap(ui,"tab-local-history");c.replace(ui,"history-search","Before restore")
            c.wait(lambda:len(c.rows(ui))==1 and c.text_(ui,dirty),"durable safety snapshot is not the dirty working copy")
            c.tap(ui,"history-back");normal_exit(ui)
            records.append("dirty whole restore; explicit confirmation, cancel, native one-step undo and redo; byte-exact BOM/CRLF")
        with c.inspector.Inspector(a.binary.resolve(),t/"auto",[doc],state=state,autosave=True,size=(1720,1020)) as ui:
            c.tap(ui,"mode-editor");c.replace(ui,"input",after);c.wait(lambda:doc.read_bytes()==bom+after.encode(),"autosave not ready")
            open_old(ui);c.tap(ui,"history-restore-confirm");c.wait(lambda:doc.read_bytes()==bom+before.encode(),"restored edit did not use normal autosave")
            c.key(ui,"z",cmd=True);c.wait(lambda:doc.read_bytes()==bom+after.encode(),"Undo after autosave")
            normal_exit(ui)
            records.append("normal restart persists safety snapshot; autosaved restore and undo")
        # A disk change during a real confirmation cannot supply consent for replacing another source.
        with c.inspector.Inspector(a.binary.resolve(),t/"external",[doc],state=state,autosave=False,watching=False,size=(1720,1020)) as ui:
            c.tap(ui,"mode-editor");c.replace(ui,"input",dirty);open_old(ui)
            doc.write_bytes(bom+b"external")
            # A watcher/poll can invalidate the confirmation before the click
            # reaches the native frame. Both interleavings must refuse the
            # restore, keep the external bytes, and report the changed copy.
            if c.node(ui,"history-restore-confirm"):
                try:c.tap(ui,"history-restore-confirm")
                except AssertionError as e:
                    if c.node(ui,"history-restore-confirm") or not any(msg in str(e) for msg in ("no element with key", "no key history-restore-confirm")):raise
            c.wait(lambda:c.text_(ui,"Restore not applied") or c.text_(ui,"working copy changed"),"no refusal for external change")
            assert doc.read_bytes()==bom+b"external"
            c.tap(ui,"history-back");assert c.text_(ui,dirty) or c.node(ui,"input"),"editor not mounted"
            records.append("external replacement does not overwrite source")
        # Exact selected old version includes BOM; a no-BOM working document must not get silently converted.
        doc.write_bytes(b"no bom")
        with c.inspector.Inspector(a.binary.resolve(),t/"encoding",[doc],state=state,autosave=False,size=(1720,1020)) as ui:
            c.tap(ui,"tab-local-history");c.replace(ui,"history-search","Original on disk")
            c.wait(lambda:c.rows(ui) and c.text_(ui,"Original on disk"),"missing prior encoding")
            old=min(c.rows(ui),key=lambda k:int(k.rsplit("-",1)[1]));c.tap(ui,old)
            c.wait(lambda:c.text_(ui,"BOM differs"),"no stated encoding limitation")
            c.tap(ui,"history-restore");assert not c.node(ui,"history-restore-confirm")
            assert doc.read_bytes()==b"no bom";records.append("different BOM explicitly blocked; original unchanged")
    a.out.parent.mkdir(parents=True,exist_ok=True);a.out.write_text(json.dumps({"binary_sha256":c.hashfile(a.binary),"checks":records},indent=2))
if __name__=="__main__":main()
