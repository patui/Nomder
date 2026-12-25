#!/usr/bin/env python3
"""Independent exact #116/#121 reviewer-repro replays, no product edits."""
import argparse,hashlib,json,runpy,traceback
from pathlib import Path
BOM=b"\xef\xbb\xbf"
def sha(x):return hashlib.sha256(x).hexdigest()
def main():
    p=argparse.ArgumentParser();p.add_argument("binary",type=Path);p.add_argument("out",type=Path);p.add_argument("--helper-dir",type=Path,required=True);p.add_argument("--delete-suite",type=Path,required=True);p.add_argument("--expected-version",required=True);p.add_argument("--elf-sha",required=True);p.add_argument("--baseline",action="store_true");p.add_argument("--case",action="append")
    a=p.parse_args();a.out.mkdir();assert sha(a.binary.read_bytes())==a.elf_sha and a.expected_version.encode() in a.binary.read_bytes()
    h=runpy.run_path(str(a.delete_suite));trace=h["prep"](a.helper_dir);h=h["prep"].__globals__
    c=h["c"];t=h["t"];key=h["key"];evt=h["evt"];node=h["node"];save=h["save"];screen=h["screen"];pending=h["pending"];no_pending=h["no_pending"]
    H=h["H"];T=h["T"];R=h["R"]
    cases={}
    def case(name,*args,**kw):
        cases[name]=lambda out: text_run(out,*args,**kw)
    def text_run(run,source_prefix,visible_prefix,opening,label,closing,suffix,key_name,selection=False,reverse=False):
        run.mkdir();path=run/"Actual.md"
        def raw(v):return source_prefix+(opening+v+closing if v else "")+suffix
        def view(v):return visible_prefix+v+suffix
        path.write_bytes(BOM+raw(label).encode());lo=len(visible_prefix.encode())
        initial=lo+len(label.encode()) if key_name=="Backspace" or reverse else lo
        with H["H"]["Inspector"](a.binary,run/"host",[path],watching=True,autosave=False,size=(1120,860),theme="light",duration=180) as ui:
            ui.rpc("hello",timeout=45);observe=trace(ui,run,[path]);c("mode",ui,"live",view(label));c("pointer",ui,initial);c("selected",ui,[initial,initial])
            if selection:
                for _ in label:key(ui,"Left" if reverse else "Right",shift=True)
                before=[initial,lo if reverse else lo+len(label.encode())];c("selected",ui,before)
            else:before=[initial,initial]
            screen(ui,run,"before-user-repro")
            states=[(label,before)]
            value=label
            for i in range(1 if selection else len(label)):
                last=value
                previous=states[-1][1]
                key(ui,key_name);c("idle",ui)
                if pending(ui):
                    screen(ui,run,"actual-pending-"+str(i+1))
                    save(ui,path,raw(last))
                    assert a.baseline,("candidate unexpectedly pending",i+1)
                    ui.tap("mode-preview");c("idle",ui);assert pending(ui)
                    ui.tap("live-discard");no_pending(ui);c("display",ui,view(last));c("selected",ui,previous);c("mode",ui,"preview")
                    return dict(classification="pending_locked",accepted_before=i,cause=key_name,selected=selection,exact_source_sha=sha(path.read_bytes()))
                assert not a.baseline or i<len(label)-1 and not selection, "reported final removal was not locked"
                value="" if selection else (value[:-1] if key_name=="Backspace" else value[1:])
                caret=lo+len(value.encode()) if key_name=="Backspace" and not selection else lo
                c("display",ui,view(value));c("selected",ui,[caret,caret]);no_pending(ui)
                states.append((value,[caret,caret]));observe("ordinary_delete_step",dict(step=i+1,before_bytes=len(last.encode()),after_bytes=len(value.encode()),selected=selection,exact_caret=caret))
            assert not a.baseline;save(ui,path,raw(""));screen(ui,run,"after-final-native-deletion")
            # Every actual ordinary key yields precisely one canonical
            # Undo and restores its original directed source selection.
            for v,sel in reversed(states[:-1]):
                key(ui,"z",cmd=True);c("display",ui,view(v));c("selected",ui,sel);save(ui,path,raw(v));no_pending(ui)
            for v,sel in states[1:]:
                key(ui,"z",cmd=True,shift=True);c("display",ui,view(v));c("selected",ui,sel);save(ui,path,raw(v));no_pending(ui)
            # Continue typing without leaving the actual field. Original
            # surrounding text/markup is untouched.
            evt(ui,type="type",text="Z");c("display",ui,view("Z"));no_pending(ui)
            raw_typed=source_prefix+"Z"+suffix;save(ui,path,raw_typed)
            key(ui,"z",cmd=True);c("display",ui,view(""));save(ui,path,raw(""))
            c("mode",ui,"preview");c("mode",ui,"editor",raw(""));c("mode",ui,"live",view(""))
            screen(ui,run,"after-continuation-undo-mode-roundtrip")
            return dict(classification="accepted_exact",ordinary_native_actions=len(states)-1,directed_selection=selection,undo_redo_each=True,continued_same_field=True,mode_roundtrip=True,source_sha=sha(path.read_bytes()))
    for k in ("Backspace","Delete"):
        case("bold-four-"+k.lower(),"a ","a ","**","bold","**"," c\n",k)
        case("bold-single-"+k.lower(),"a ","a ","**","b","**"," c\n",k)
    for label,op,word,cl,prefix,suffix in [
        ("italic","*","ital","*","a "," c\n"),("strike","~~","strk","~~","a "," c\n"),
        ("code","`","code","`","a "," c\n"),("link","[","link","](https://example.com)","see "," end\n")]:
        case(label+"-backspace",prefix,prefix,op,word,cl,suffix,"Backspace")
    case("heading-last","# Title ","Title ","**","b","**","\n","Backspace")
    case("list-last","- item ","item ","**","b","**","\n","Backspace")
    case("selected-bold-shift-right","a ","a ","**","bold","**"," c\n","Delete",selection=True)
    case("selected-bold-shift-left","a ","a ","**","bold","**"," c\n","Delete",selection=True,reverse=True)
    def cell(run,k):
        # Explicit edge pipes, one-column native GFM table. Row and model
        # identities must remain exact when final run disappears.
        raw,shown,start=T["fixture"](R["raw_table"]([["**a**"],["**a**"]],headers=("A",)))
        want=raw.replace("| **a** |\r\n","|  |\r\n",1)
        with R["c"]("host",a.binary,run,raw,shown,watching=True,autosave=False,duration=180) as(ui,path,st):
            observe=trace(ui,run,[path]);t("activate",ui,start,1,0,"a");key(ui,"End" if k=="Backspace" else "Home",cmd=True)
            at=1 if k=="Backspace" else 0;t("selected",ui,start,1,0,[at,at]);screen(ui,run,"before-single-rich-cell-delete")
            key(ui,k);c("idle",ui)
            if pending(ui):
                assert a.baseline;save(ui,path,raw);screen(ui,run,"real-pending-cell");ui.tap("live-cell-discard");no_pending(ui);t("cell",ui,start,1,0,"a");t("selected",ui,start,1,0,[at,at])
                return dict(classification="pending_locked",source_sha=sha(path.read_bytes()))
            assert not a.baseline;t("cell",ui,start,1,0,"");t("selected",ui,start,1,0,[0,0]);t("cell_label_contains",ui,start,2,0,"a");save(ui,path,want)
            key(ui,"z",cmd=True);t("cell",ui,start,1,0,"a");t("selected",ui,start,1,0,[at,at]);save(ui,path,raw)
            key(ui,"z",cmd=True,shift=True);t("cell",ui,start,1,0,"");save(ui,path,want);no_pending(ui)
            evt(ui,type="type",text="Z");t("cell",ui,start,1,0,"Z");save(ui,path,want.replace("|  |\r\n","| Z |\r\n",1));key(ui,"z",cmd=True);t("cell",ui,start,1,0,"");save(ui,path,want)
            c("mode",ui,"preview");c("mode",ui,"editor",want);screen(ui,run,"cell-after-roundtrip")
            return dict(classification="accepted_exact",single_column=True,duplicate_sibling_unchanged=True,continued_same_cell=True,undo_redo=True,source_sha=sha(path.read_bytes()))
    for k in ("Backspace","Delete"):cases["cell-single-"+k.lower()]=lambda run,k=k:cell(run,k)
    if a.case:cases={k:cases[k] for k in a.case}
    receipt=dict(exact_version=a.expected_version,elf_sha256=a.elf_sha,baseline=a.baseline,cases={},failures={})
    for name,fn in cases.items():
        try:receipt["cases"][name]=fn(a.out/name)
        except Exception as exc:receipt["failures"][name]=dict(error=repr(exc),traceback=traceback.format_exc());print("FAIL",name,repr(exc),flush=True)
        else:print(name,receipt["cases"][name]["classification"],flush=True)
        (a.out/"receipt.json").write_text(json.dumps(receipt,indent=2))
    receipt["complete"]=not receipt["failures"] and len(receipt["cases"])==len(cases)
    (a.out/"receipt.json").write_text(json.dumps(receipt,indent=2));raise SystemExit(0 if receipt["complete"] else 1)
if __name__=="__main__":main()
