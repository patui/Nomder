"""Acceptance-only actual event recorder; synthetic fixtures, no content payload in timeline."""
from datetime import datetime,timezone
import hashlib,json,time
from pathlib import Path
def attach(ui,folder,files):
    original=ui.rpc
    log=Path(folder)/"actual-action-timeline.jsonl"
    sequence=0
    def digest(v):
        b=v.encode() if isinstance(v,str) else bytes(v)
        return {"bytes":len(b),"sha256":hashlib.sha256(b).hexdigest()}
    def redacted(obj):
        if isinstance(obj,list):return [redacted(v) for v in obj]
        if isinstance(obj,dict):
            return {k:(digest(v) if k in ("text","preedit","commit","clipboard","content") and isinstance(v,str) else redacted(v)) for k,v in obj.items()}
        return obj
    def snapshot():
        z=original("tree",timeout=15)
        nodes=z["tree"]["elements"]
        n=next((n for n in nodes if n.get("key")=="input" and n.get("opacity",1)>.5 and not n.get("exiting")),None)
        f={}
        if n is not None:f={"selection":n.get("selection"),"caret":n.get("caret"),"focused":n.get("focused"),"visible_content":digest(n.get("text")or"")}
        active=[n.get("key")for n in nodes if n.get("opacity",1)>.5 and not n.get("exiting") and
          ((n.get("key")or"").startswith(("live-rows-scroll-","editor-scroll-","scroll-","live-pending","live-cell-pending")) or n.get("key") in ("history-sidebar","live-math-draft-dialog","live-mermaid-draft-dialog","insertion-dialog","settings-content"))]
        disks=[dict(index=i,**digest(Path(p).read_bytes()))for i,p in enumerate(files)if Path(p).is_file()]
        return dict(frame=z.get("frame"),revision=z.get("revision"),native_viewports_and_guards=active,input=f,disk_sha256=disks)
    def stamp():return datetime.now(timezone.utc).isoformat()
    def emit(row):
        with log.open("a",encoding="utf-8")as out:out.write(json.dumps(row,ensure_ascii=False,sort_keys=True)+"\n");out.flush()
    def record(label,meta):
        emit(dict(kind="observation",timestamputc=stamp(),monotonic_ns=time.monotonic_ns(),label=label,evidence=meta))
    def rpc(method,params=None,*,timeout=12):
        nonlocal sequence
        if method not in ("input","window.resize"):return original(method,params,timeout=timeout)
        sequence+=1;q=sequence;start=time.monotonic_ns()
        emit(dict(kind="before_real_action",sequence=q,timestamputc=stamp(),monotonic_ns=start,method=method,action=redacted(params or {}),observed=snapshot()))
        try:result=original(method,params,timeout=timeout)
        except Exception as error:
            emit(dict(kind="action_failed",sequence=q,timestamputc=stamp(),monotonic_ns=time.monotonic_ns(),error_type=type(error).__name__));raise
        emit(dict(kind="after_real_action",sequence=q,timestamputc=stamp(),elapsed_us=(time.monotonic_ns()-start)//1000,ack=redacted(result),observed=snapshot()))
        return result
    ui.rpc=rpc
    return record
