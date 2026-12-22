#!/usr/bin/env python3
"""Stage C actual framebuffer red scenarios for a dedicated Nomder test build."""
import argparse
import json
import os
from pathlib import Path
import re
import select
import shutil
import subprocess
import time

from control import Control, until
from fixtures import CODE_START, SEAM, check_one, create, digest

W,H=957,522


def key(name,**mods):
    return {"t":0,"type":"key","name":name,**mods}


def tap(name):
    return {"t":0,"type":"tap","key":name}


def paste(text):
    return {"t":0,"paste":text}


def compact(text):
    return re.sub(r"[^A-Z0-9]","",text.upper())


class App:
    def __init__(self,binary,path,root,control,icd,ocr):
        self.root=root
        self.ocr=ocr
        self.data=bytearray()
        self.seq=0
        self.log=(root/"app.stderr").open("wb")
        env=dict(os.environ, NOMDER_STATE_DIR=str(root/"state"), NOMDER_REMOTE_IMAGES="0",
                 NOMDER_AUTO_SAVE="0",NOMDER_FILE_WATCH="0",NOMDER_CONTINUOUS_TEST_CONTROL=str(control.path),
                 RUNE_CPU_FIRST="off", RUNE_GPU_BACKEND="vulkan", WGPU_BACKEND="vulkan",
                 VK_DRIVER_FILES=str(icd),VK_ICD_FILENAMES=str(icd),VK_LOADER_DEBUG="driver",LP_NUM_THREADS="2")
        argv=[str(binary),str(path),"--inspect-socket","stdin","--realtime","--duration","240",
              "--size",f"{W}x{H}","--scale","1","--theme","light","--fps","60"]
        try:
            self.process=subprocess.Popen(argv,cwd=root,env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                                          stderr=self.log,bufsize=0)
        except BaseException:
            self.log.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self,*_):
        try:
            if self.process.poll() is None:
                self.process.terminate()
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait()
        finally:
            self.process.stdin.close()
            self.process.stdout.close()
            self.log.close()

    def alive(self):
        if self.process.poll() is not None:
            raise AssertionError(f"test app exited with code {self.process.returncode}; see app.stderr")

    def rpc(self,method,params=None,timeout=35):
        self.alive()
        self.seq+=1
        ident=self.seq
        request=(json.dumps({"jsonrpc":"2.0","id":ident,"method":method,"params":params or {}})+"\n").encode()
        # RPC requests are much smaller than PIPE_BUF; still handle a short write if interrupted.
        while request:
            count=os.write(self.process.stdin.fileno(),request)
            request=request[count:]
        due=time.monotonic()+timeout
        while True:
            newline=self.data.find(b"\n")
            if newline>=0:
                line=bytes(self.data[:newline])
                del self.data[:newline+1]
                if not line.startswith(b"{"):
                    continue
                reply=json.loads(line)
                if reply.get("id") is None and "method" in reply:
                    continue
                assert reply["id"]==ident,reply
                if "error" in reply:
                    raise AssertionError(f"{method} returned {reply['error']}")
                return reply["result"]
            remain=due-time.monotonic()
            if remain<=0 or not select.select([self.process.stdout],[],[],remain)[0]:
                raise AssertionError(f"{method} RPC timed out")
            chunk=os.read(self.process.stdout.fileno(),65536)
            if not chunk:
                raise AssertionError(f"{method} RPC ended before its result")
            self.data.extend(chunk)
            if len(self.data)>16*1024*1024:
                raise AssertionError("oversize inspector response")

    def start(self):
        hello=self.rpc("hello",timeout=60)
        assert hello["protocol"]=="rune-inspect" and hello["transport"]=="stdin",hello

    def send(self,*events):
        result=self.rpc("input",{"events":events,"awaitFrame":True,"timeout":30})
        assert result["dispatched"]>0 and result["presented"],result

    def element(self,key_name,selector=lambda e:True):
        got=self.rpc("find",{"key":key_name,"limit":4})
        return next((item for item in got["candidates"] if selector(item)),None)

    def expect(self,key_name,selector=lambda e:True):
        return until(f"GUI element {key_name}",lambda:self.element(key_name,selector),check=self.alive)

    def goto_page(self,page):
        self.expect("page-jump")
        self.send(tap("page-jump"))
        self.send(key("a",cmd=True),paste(str(page)))
        self.expect("page-jump",lambda e:e.get("text")==str(page))
        self.send(key("Enter"))
        self.expect("page-jump",lambda e:e.get("text")==str(page))

    def pixels(self,name,*markers,exclude=()):
        """Prove requested synthetic words really made it to the framebuffer, not just DOM text."""
        def attempt():
            file=self.root/f"{name}.png"
            file.unlink(missing_ok=True)
            shot=self.rpc("snap",{"path":str(file)})
            assert shot["frame"]>0,shot
            result=subprocess.run([self.ocr,str(file),"stdout","--psm","11","-l","eng"],
                                  capture_output=True,text=True,timeout=12,check=True)
            (self.root/f"{name}.ocr.txt").write_text(result.stdout)
            got=compact(result.stdout)
            if all(compact(word) in got for word in markers) and not any(compact(word) in got for word in exclude):
                return shot
            return None
        return until(f"frame {name}: {markers}",attempt,timeout=35,check=self.alive)

    def verify_no_fallback(self):
        log=(self.root/"app.stderr").read_text(errors="replace")
        assert 'Using "llvmpipe' in log and "libvulkan_lvp.so" in log, "software Vulkan path was not proven"
        assert not any(code in log for code in ("CpuPainter","GPU unavailable","no GPU adapter")), "renderer fallback"


def first_page(app,manifest):
    app.start()
    app.expect("large-reader")
    app.expect("page-jump",lambda e:e.get("text")=="1")
    app.pixels("first-paged",manifest["markers"]["FIRST"])


def ensure_page_two(app,manifest):
    # The held semantic path must not block the ordinary original page index / next control.
    app.expect("page-count",lambda e:e.get("text","").startswith("/") and
               e["text"].split()[-1].isdigit() and int(e["text"].split()[-1])>=2)
    app.goto_page(2)
    app.pixels("second-paged",manifest["markers"]["FENCE"])


def ready_case(args,root,path,record):
    ctl=Control(root/"control",["publish-plan","publish-anchor"])
    with App(args.binary,path,root,ctl,args.icd,args.ocr) as app:
        first_page(app,record)
        app.expect("continuous-status",lambda e:"prepar" in e.get("text","").lower())
        s=ctl.get_state(app.alive,lambda s:s["mode"]=="paged" and s["status"]=="planning")
        gate=ctl.arrival("publish-plan",app.alive)
        assert s["epoch"]==gate["epoch"],(s,gate)
        ensure_page_two(app,record)
        # Whole-file source Find and the old controls remain useful while conversion is held.
        app.send(key("f",cmd=True))
        app.expect("find")
        app.send(paste(record["markers"]["FENCE"]))
        app.send(tap("next"))
        app.expect("disk-hit-1",lambda e:e.get("text")==record["markers"]["FENCE"])
        app.send(tap("close-find"))
        ensure_page_two(app,record)
        ctl.release(gate)
        ctl.get_state(app.alive,lambda s:s["mode"]=="paged" and s["status"]=="ready")
        app.expect("continuous-open")
        app.send(tap("continuous-open"))
        delayed=ctl.arrival("publish-anchor",app.alive)
        assert delayed["epoch"]==gate["epoch"] and delayed["source_byte"]==CODE_START,delayed
        app.expect("page-jump",lambda e:e.get("text")=="2")
        app.pixels("awaiting-target-still-paged",record["markers"]["FENCE"])
        ctl.release(delayed)
        ctl.get_state(app.alive,lambda s:s["mode"]=="continuous" and s["source_byte"]==CODE_START and s["epoch"]==gate["epoch"])
        app.expect("continuous-view")
        app.pixels("converted-same-source-anchor",record["markers"]["FENCE"])
        request="seek-real-old-seam"
        ctl.seek(request,record["offsets"]["LEFT"])
        ctl.get_state(app.alive,lambda s:s["mode"]=="continuous" and
                      s.get("last_seek")==request and s["source_byte"]==record["offsets"]["LEFT"])
        # Both markers are deliberately on different OLD physical pages; a single rendered
        # frame with both in the viewport cannot be explained by old page navigation.
        assert record["offsets"]["LEFT"]<SEAM==record["offsets"]["RIGHT"]
        app.pixels("both-sides-of-old-page-seam",record["markers"]["LEFT"],record["markers"]["RIGHT"])
        before_wheel=ctl.get_state(app.alive,lambda s:s["mode"]=="continuous")
        assert isinstance(before_wheel["viewport_offset"],(int,float)),before_wheel
        app.send({"t":0,"type":"wheel","x":W//2,"y":int(H*.65),"dy":-48,"precise":True})
        ctl.get_state(app.alive,lambda s:s["mode"]=="continuous" and s["epoch"]==gate["epoch"] and
                      s["frame"]>before_wheel["frame"] and s["viewport_offset"]>before_wheel["viewport_offset"])
        app.expect("continuous-view")
        app.pixels("wheel-after-seam",record["markers"]["RIGHT"])
        app.verify_no_fallback()
    assert digest(path)==record["sha256"]


def compatibility_case(args,root,path,record):
    ctl=Control(root/"control",[])
    with App(args.binary,path,root,ctl,args.icd,args.ocr) as app:
        first_page(app,record)
        state=ctl.get_state(app.alive,lambda s:s["mode"]=="paged" and s["status"]=="compatibility")
        assert state["reason"]=="unsupported",state
        app.expect("continuous-status",lambda e:"compatib" in e.get("text","").lower())
        assert app.element("continuous-view") is None
        count=app.expect("page-count",lambda e:bool(re.fullmatch(r"/\s*\d+",e.get("text",""))))
        final=int(count["text"].split()[-1])
        assert final>2,final
        app.goto_page(final)
        # FINAL is at the end of the 18 MiB file. Move to the bottom of the *page* viewport,
        # not the entire book via a new continuous route; Ctrl+End is not required/simulated.
        for _ in range(4):
            app.send({"t":0,"type":"wheel","x":W//2,"y":int(H*.8),"dy":-4400,"precise":True})
        app.pixels("compatibility-tail-not-discarded",record["markers"]["FINAL"])
        assert app.element("continuous-view") is None
        app.verify_no_fallback()
    assert digest(path)==record["sha256"]


def stale_case(args,root,path,record,replace_path,replacement):
    ctl=Control(root/"control",["publish-anchor"])
    with App(args.binary,path,root,ctl,args.icd,args.ocr) as app:
        first_page(app,record)
        ctl.get_state(app.alive,lambda s:s["status"]=="ready")
        ensure_page_two(app,record)
        app.send(tap("continuous-open"))
        old=ctl.arrival("publish-anchor",app.alive)
        assert old["source_byte"]==CODE_START
        # This path is only the private, generated mutable copy inside this scenario directory.
        assert path.parent==root and path.name=="active.md"
        new=root/"replacement-write.tmp"
        with replace_path.open("rb") as src,new.open("xb") as dest:
            shutil.copyfileobj(src,dest)
            dest.flush()
            os.fsync(dest.fileno())
        assert new.stat().st_size==path.stat().st_size
        os.replace(new,path)
        app.send(key("r",cmd=True))
        fresh=ctl.get_state(app.alive,lambda s:s["epoch"]!=old["epoch"] and s["mode"]=="paged")
        app.expect("page-jump",lambda e:e.get("text")=="1")
        app.pixels("same-path-real-reload",replacement["markers"]["FIRST"],exclude=(record["markers"]["FIRST"],))
        ctl.release(old,deliver_superseded=True)
        ctl.get_state(app.alive,lambda s:s["epoch"]==fresh["epoch"] and s["mode"]=="paged" and
                      s.get("last_discarded")==old["ticket"] and s["frame"]>=fresh["frame"])
        assert app.element("continuous-view") is None
        app.expect("page-jump",lambda e:e.get("text")=="1")
        app.pixels("stale-completion-did-not-switch-or-jump",replacement["markers"]["FIRST"],
                   exclude=(record["markers"]["FIRST"],record["markers"]["FENCE"]))
        app.verify_no_fallback()
    assert digest(path)==replacement["sha256"]


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixtures-only",action="store_true")
    p.add_argument("--binary",type=Path,help="dedicated experimental Nomder test executable")
    p.add_argument("--icd",type=Path,help="Mesa Lavapipe JSON on this test host")
    p.add_argument("--ocr",default="tesseract",help="local English Tesseract binary")
    p.add_argument("--scenario",choices=["all","ready","compatibility","stale"],default="all")
    p.add_argument("new_output",type=Path)
    args=p.parse_args()
    if not args.fixtures_only and (not args.binary or not args.icd or not shutil.which(args.ocr)):
        p.error("actual UI replay requires a test binary, software Vulkan ICD, and local Tesseract")
    root=args.new_output.resolve()
    root.mkdir(mode=0o700,parents=True)
    fixtures=root/"fixtures"
    docs=create(fixtures)
    if args.fixtures_only:
        print("PASS: three generated file hashes, exact offsets, old physical cuts, and same-size replacement")
        return
    args.binary=args.binary.resolve()
    args.icd=args.icd.resolve()
    args.ocr=shutil.which(args.ocr)
    assert args.binary.is_file() and args.icd.is_file()
    for scenario in ("ready","compatibility","stale"):
        if args.scenario not in (scenario,"all"):
            continue
        case=root/scenario
        case.mkdir(mode=0o700)
        chosen="compatibility" if scenario=="compatibility" else "initial"
        record=docs[chosen]
        path=case/"active.md"
        shutil.copyfile(fixtures/record["name"],path)
        check_one(path,record)
        if scenario=="ready":
            ready_case(args,case,path,record)
        elif scenario=="compatibility":
            compatibility_case(args,case,path,record)
        else:
            replacement=docs["replacement"]
            stale_case(args,case,path,record,fixtures/replacement["name"],replacement)
        print(f"PASS {scenario}: real framebuffer and source-generation assertions")

if __name__=="__main__":
    main()
