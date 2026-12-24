#!/usr/bin/env python3
"""Actual first native pointer acceptance: synthetic duplicate physical cells.
Calibrate against a real editable reference, never click the candidate twice.
Baseline mode confirms observed old terminal-caret bug, not a setup failure.
"""
import argparse,hashlib,json,runpy,time,traceback
from pathlib import Path
EOL="\r\n"
H={};T={}
def c(n,*a,**kw):return H[n](*a,**kw)
def t(n,*a,**kw):return T[n](*a,**kw)
def bind(d):
    global H,T
    T=runpy.run_path(str(d/"verify-live-table.py"))
    H=runpy.run_path(str(d/"verify-live-code.py"));H["bind"].__globals__["HELPER_DIR"]=d;H["bind"](d)
    T["call"].__globals__["H"]=H
def caret(ui,start,r,col,value,count):
    c("key",ui,"Home",cmd=True)
    for _ in range(count):c("key",ui,"Right")
    at=len(value[:count].encode())
    t("selected",ui,start,r,col,[at,at])
    return c("until",lambda:(c("node",ui,t("ik",start,r,col)) or {}).get("caret"),"actual caret missing")
def click(ui,point):
    time.sleep(.63);c("event",ui,type="tap",x=point[0],y=point[1])
def rect(ui,start,r,col):return c("actual_node",ui,t("ck",start,r,col))["rect"]
def actual_theme(ui,run,theme,shown):
    # The host CLI's theme is not the product Appearance setting. Explicit
    # native controls followed by actual framebuffer luma establish theme.
    if theme=="dark":
        ui.tap("more");ui.tap("settings")
        c("until",lambda:c("node",ui,"settings-dark"),"Appearance dark setting absent")
        ui.tap("settings-dark");ui.tap("settings-back");c("mode",ui,"live",shown);c("idle",ui)
    from PIL import Image
    from statistics import median
    shot=run/("actual-product-"+theme+"-theme.png");c("screenshot",ui,shot)
    with Image.open(shot)as image:
        im=image.convert("RGB");w,h=im.size
        # Lower viewport area contains actual background. Sample a grid, not
        # a single lucky pixel, away from the chrome/bottom status text.
        vals=[sum(im.getpixel((x,y)))/3 for y in range(int(.66*h),int(.91*h),max(1,h//64))for x in range(int(.1*w),int(.9*w),max(1,w//64))]
    luma=median(vals)
    assert (luma<100 if theme=="dark" else luma>180),("actual product theme not presented",theme,luma)
    return luma

def one(binary,run,spec,baseline):
    authored,visible,count,source_at,size,scale,theme=spec
    row="| "+authored+" | Peer |"+EOL
    table="| Header | Peer |"+EOL+"| :--- | ---: |"+EOL+row+row
    raw,shown,start=t("fixture",table)
    with c("host",binary,run,raw,shown,size=size,scale=scale,theme=theme,duration=240) as (ui,p,st):
        theme_luma=actual_theme(ui,run,theme,shown)
        static=t("grid",ui,start,3,2)
        t("activate",ui,start,1,0,visible)
        if visible:
            if visible.startswith("中文ABC") and len(visible)>30 and 0<count<len(visible):
                base=caret(ui,start,1,0,visible,0)
                for i in range(1,len(visible)-2):
                    x=caret(ui,start,1,0,visible,i)
                    if x[1]>base[1]+base[3]*.5:
                        y=caret(ui,start,1,0,visible,i+1)
                        if abs(x[1]-y[1])<2 and y[0]>x[0]:
                            count=source_at=i
                            break
                else:raise AssertionError("fixture did not expose actual second wrapped line")
            if count==len(visible):
                a=caret(ui,start,1,0,visible,count-1);b=caret(ui,start,1,0,visible,count);fraction=.82
            else:
                a=caret(ui,start,1,0,visible,count);b=caret(ui,start,1,0,visible,count+1);fraction=.18
            assert abs(a[1]-b[1])<2 and b[0]>a[0],("calibration must be within actual visual row",a,b)
            target=len(visible[:count].encode())
            point=(a[0]+fraction*(b[0]-a[0]),a[1]+a[3]*.5)
        else:
            a=caret(ui,start,1,0,"",0); b=a; target=0; point=(a[0]+2,a[1]+a[3]*.5)
        rx,ry,rw,rh=rect(ui,start,1,0)
        assert rx<=point[0]<rx+rw and ry<=point[1]<ry+rh
        click(ui,point);t("selected",ui,start,1,0,[target,target])
        c("screenshot",ui,run/"actual-calibration-reference.png")
        # The target remains static. Geometry is recalculated from the actual
        # native grid *after* calibration (row height may change).
        tx,ty,tw,th=rect(ui,start,2,0)
        assert abs(rw-tw)<=2 and abs(rh-th)<=3,(rw,rh,tw,th)
        pt=(tx+point[0]-rx,ty+point[1]-ry)
        assert tx<pt[0]<tx+tw and ty<pt[1]<ty+th
        vx,vy,vw,vh=c("actual_node",ui,"live-viewport")["rect"]
        assert vx<pt[0]<vx+vw and vy<pt[1]<vy+vh,(pt,[vx,vy,vw,vh])
        assert not c("node",ui,t("ik",start,2,0)),"target already activated"
        c("screenshot",ui,run/"static-never-activated-target.png")
        click(ui,pt);n=t("cell",ui,start,2,0,visible)
        actual=n["selection"]
        if baseline:
            assert target!=len(visible.encode()) and actual==[len(visible.encode())]*2,(target,actual)
            # Demonstrate exact actual old insertion, not just inspection.
            source_at=len(authored);expected_visible=visible+"Q"
        else:
            assert actual==[target,target],("first pointer incorrect",actual,target,pt)
            expected_visible=visible[:count]+"Q"+visible[count:]
        c("no_write",p,raw,st);c("screenshot",ui,run/"first-and-only-target-click.png")
        expected_row=("|  Q| Peer |"+EOL if not authored else "| "+authored[:source_at]+"Q"+authored[source_at:]+" | Peer |"+EOL)
        source_at_row=len(raw)-len(EOL+"After"+EOL)-len(row)
        assert raw[source_at_row:source_at_row+len(row)]==row
        want=raw[:source_at_row]+expected_row+raw[source_at_row+len(row):]
        c("event",ui,type="type",text="Q");t("cell",ui,start,2,0,expected_visible)
        c("save",ui,p,want);c("screenshot",ui,run/"first-pointer-exact-source-edit.png")
        c("key",ui,"z",cmd=True);t("cell",ui,start,2,0,visible)
        t("selected",ui,start,2,0,actual);c("save",ui,p,raw)
        c("key",ui,"z",cmd=True,shift=True);t("cell",ui,start,2,0,expected_visible);c("save",ui,p,want)
        c("mode",ui,"editor",want);c("exact",p,want)
        return dict(actual_product_background_luma=theme_luma,reference_point=point,never_activated_point=pt,reference_carets=[a,b],expected_selection=[target]*2,actual_selection=actual,static_grid=static,exact_source_insertion=True,undo_redo=True,baseline_gap="WRONG_TERMINAL_CARET" if baseline else None)
def startup_records(run,expected):
    records=[]
    for log in run.rglob("nomder-app.log*"):
        for line in log.read_text().splitlines():
            try:r=json.loads(line)
            except ValueError:continue
            if r.get("target")=="app" and r.get("event")=="startup":
                records.append(dict(file=str(log.relative_to(run)),version=r.get("fields",{}).get("build_version")))
    assert records and all(r["version"] for r in records),("missing actual startup identity",run,records)
    if expected is not None:assert all(r["version"]==expected for r in records),(expected,records)
    return records

def main():
    p=argparse.ArgumentParser();p.add_argument("binary",type=Path);p.add_argument("output",type=Path);p.add_argument("--helper-dir",type=Path,default=Path(__file__).parent);p.add_argument("--expected-version");p.add_argument("--baseline",action="store_true");p.add_argument("--case",action="append");a=p.parse_args()
    out=a.output.resolve();out.mkdir(parents=True,exist_ok=False);bind(a.helper_dir)
    # Long enough to wrap at 584 logical pixels. One calibrated visible caret
    # near the beginning of second rendered line selected by actual geometry.
    wide=(1120,860);narrow=(620,900);long="中文ABC"*10
    cases={
      "ascii":("AlphaBeta","AlphaBeta",2,2,wide,1,"light"),
      "ascii-start":("AlphaBeta","AlphaBeta",0,0,wide,1,"light"),
      "cjk":("中文测试","中文测试",1,1,wide,1,"light"),
      "cjk-start":("中文测试","中文测试",0,0,wide,1,"light"),
      "emoji":("甲😀乙🙂丙","甲😀乙🙂丙",2,2,wide,1,"light"),
      "dark-narrow":("棕色狐狸测试中","棕色狐狸测试中",3,3,narrow,1.5,"dark"),
      "wrapped":(long,long,26,26,narrow,1.5,"dark"),
    }
    if not a.baseline:cases.update({
      "ascii-end":("AlphaBeta","AlphaBeta",9,9,wide,1,"light"),
      "cjk-end":("中文测试","中文测试",4,4,wide,1,"light"),
      "emoji-end":("甲😀乙🙂丙","甲😀乙🙂丙",5,5,wide,1,"light"),
      "rich-start":("**中文😀**","中文😀",0,2,wide,1,"light"),
      "rich-end":("**中文😀**","中文😀",3,5,wide,1,"light"),
      "code-end":("`alpha`","alpha",5,6,wide,1,"light"),
      "link-end":("[Label](https://example.invalid)","Label",5,6,wide,1,"light"),
      "rich":("**中文😀** tail","中文😀 tail",2,4,wide,1,"light"),
      "code":("`alpha` tail","alpha tail",2,3,wide,1,"light"),
      "link":('[Label](https://example.invalid "title") tail',"Label tail",2,3,wide,1,"light"),
      # Empty source spelling is two original spaces around zero-width cell;
      # authored insertion at the sole trim caret (raw resolver chooses end).
      "empty":("","",0,0,wide,1,"light"),
    })
    all_names=set(cases)
    if a.case:cases={k:cases[k] for k in a.case}
    res={"binary_sha256":hashlib.sha256(a.binary.read_bytes()).hexdigest(),"baseline":a.baseline,"cases":{},"failures":{},"selected":list(cases)}
    for name,spec in cases.items():
        try:
            result=one(a.binary.resolve(),out/name,spec,a.baseline)
            result["actual_startup"]=startup_records(out/name,a.expected_version)
            res["cases"][name]=result
        except Exception as exc:res["failures"][name]={"error":repr(exc),"traceback":traceback.format_exc()};print("FAIL",name,repr(exc),flush=True)
        else:print(name,"BASELINE_RED_CONFIRMED" if a.baseline else "PASS",flush=True)
        (out/"partial.json").write_text(json.dumps(res,ensure_ascii=False,indent=2)+"\n")
    passed=not res["failures"] and len(res["cases"])==len(cases)
    res["complete_acceptance"]=passed and set(cases)==all_names and not a.baseline
    res["baseline_complete"]=passed and set(cases)==all_names and a.baseline
    (out/"result.json").write_text(json.dumps(res,ensure_ascii=False,indent=2)+"\n")
    raise SystemExit(0 if passed else 1)
if __name__=="__main__":main()
