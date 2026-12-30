#!/usr/bin/env python3
"""Historical W3b red-baseline replay: requires the pre-native-table application.
Do not run as a current production gate; verify-live-table.py tests the shipped grid."""
import argparse,hashlib,json,runpy,traceback
from pathlib import Path

def main():
 ap=argparse.ArgumentParser();ap.add_argument("binary",type=Path);ap.add_argument("output",type=Path);ap.add_argument("--helper-dir",type=Path,required=True)
 a=ap.parse_args();binary=a.binary.resolve();out=a.output.resolve();out.mkdir(parents=True,exist_ok=False)
 h=runpy.run_path(str(a.helper_dir/"verify-live-code.py"));g=h["bind"].__globals__;g["HELPER_DIR"]=a.helper_dir;h["bind"](a.helper_dir)
 eol="\r\n"
 regular="Before"+eol*2+"| Same | Same |"+eol+"| :--- | ---: |"+eol+"| Same | Same |"+eol+eol+"- [ ] Duplicate task"+eol+"+ [ ] Duplicate task"+eol
 empty="Before"+eol*2+"| A | B | C |"+eol+"| --- | --- | --- |"+eol+"| 中文 |  | |"+eol+"| Last | Keep | End |"+eol+eol+"After"+eol
 eof="| Header | Header |\n| --- | --- |\n| Same | Same |"
 def one(run,raw,needle,occ,adjacent=False):
  shown=raw.replace("- [ ] Duplicate task","Duplicate task",1).replace("+ [ ] Duplicate task","Duplicate task",1)
  with h["host"](binary,run,raw,shown,allow_raw=True) as (ui,p,stamp):
   h["mode"](ui,"preview")
   table=h["until"](lambda:next((x for x in ui.tree() if x.get("role")=="table" and x.get("rect",[0,0,0,0])[2]>0),None),"fixture must be actual rendered preview table")
   h["screenshot"](ui,run/"baseline-valid-preview-native-table.png")
   h["mode"](ui,"live",shown);h["display"](ui,shown)
   def table_nodes():
       return [x for x in ui.tree() if x.get("role")=="table" and x.get("rect",[0,0,0,0])[2]>0]
   # The real Preview outgoing transition can briefly remain in the semantic
   # tree even after the Live input is mounted. Preserve that observation;
   # assert complete absence on a stable native frame after transition.
   transient=table_nodes();(run/"preview-to-live-immediate-table-nodes.json").write_text(json.dumps(transient,indent=2)+"\n")
   h["idle"](ui)
   h["until"](lambda:not table_nodes(),"old Live still has a native table grid after actual transition/idle")
   (run/"preview-to-live-settled-table-nodes.json").write_text(json.dumps(table_nodes(),indent=2)+"\n")
   h["screenshot"](ui,run/"baseline-live-settled-raw-table.png")
   assert "|" in h["field"](ui)["text"] and h["node"](ui,"live-source-hint"),"old Live table not explicit raw"
   before=h["offset"](ui,needle,1,occ);pt=h["pointer"](ui,before);h["selected"](ui,[before,before])
   matches=[];start=0
   while (i:=raw.find(needle,start))>=0:matches.append(i);start=i+len(needle)
   assert len(matches)>occ
   idx=matches[occ]+1;expect=raw[:idx]+"X"+raw[idx:]
   at=shown.index(needle)
   for _ in range(occ):at=shown.index(needle,at+len(needle))
   view=shown[:at+1]+"X"+shown[at+1:]
   h["event"](ui,type="type",text="X");h["display"](ui,view);h["save"](ui,p,expect);h["screenshot"](ui,run/"baseline-raw-table-actual-input.png")
   h["key"](ui,"z",cmd=True);h["display"](ui,shown);h["save"](ui,p,raw)
   markers=[]
   if adjacent:markers=[h["marker_for"](ui,run,raw,i,f"baseline-task-{i}") for i in (0,1)]
   h["mode"](ui,"editor",raw);h["exact"](p,raw)
   return {"baseline_gap":"RAW_TABLE_ONLY_NO_INTERACTIVE_NATIVE_GRID","preview_proves_real_table":table.get("key"),"actual_pointer":pt,"exact_old_source_edit_undo":True,"adjacent_layout":markers,"transient_preview_table_nodes":len(transient),"settled_table_nodes":len(table_nodes())}
 cases={"duplicate-grid":lambda r:one(r,regular,"Same",3,True),"empty_and_cjk":lambda r:one(r,empty,"Keep",0),"eof_no_eol":lambda r:one(r,eof,"Same",1)}
 result={"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"cases":{},"failures":{}}
 for name,fn in cases.items():
  try:result["cases"][name]=fn(out/name)
  except Exception as x:
   result["failures"][name]={"error":repr(x),"traceback":traceback.format_exc()};print("FAIL",name,repr(x),flush=True)
  else:print(name,"BASELINE_RED_CONFIRMED",flush=True)
  (out/"partial.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
 result["baseline_complete"]=len(result["cases"])==3 and not result["failures"]
 (out/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2)+"\n")
 raise SystemExit(0 if result["baseline_complete"] else 1)
if __name__=="__main__":main()
