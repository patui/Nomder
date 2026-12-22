"""Private, bounded synthetic test gate protocol; production Nomder does not enable it."""
import json
from pathlib import Path
import re
import time

TICKET=re.compile(r"[a-z0-9][a-z0-9-]{0,63}")
PHASES={"publish-plan","publish-anchor"}


def atomic_json(path:Path,body,*,new_only=False):
    if new_only and path.exists():
        raise AssertionError(f"control already exists: {path.name}")
    tmp=path.with_name(path.name+".tmp")
    with tmp.open("x") as f:
        json.dump(body,f)
        f.write("\n")
    # Each named file here has exactly one author, in a private temp directory.
    tmp.replace(path)


def read_json(path):
    try:
        with path.open("r",encoding="utf-8") as f:
            text=f.read(4097)
    except FileNotFoundError:
        return None
    if len(text)>4096:
        raise AssertionError(f"oversize test record {path.name}")
    return json.loads(text)


def until(what,predicate,timeout=45,check=lambda: None):
    deadline=time.monotonic()+timeout
    while True:
        check()
        found=predicate()
        if found is not None and found is not False:
            return found
        if time.monotonic()>=deadline:
            raise AssertionError(f"timed out waiting for {what}")
        time.sleep(.025)


class Control:
    def __init__(self,path,hold):
        assert set(hold)<=PHASES
        self.path=path
        self.path.mkdir(mode=0o700)
        self.held=set(hold)
        atomic_json(path/"arm.json",{"version":1,"hold_once":sorted(self.held)},new_only=True)

    def arrival(self,phase,check):
        assert phase in self.held
        found=until(phase,lambda:read_json(self.path/f"arrived-{phase}.json"),check=check)
        assert found["phase"]==phase and TICKET.fullmatch(found["ticket"]),found
        assert isinstance(found["epoch"],int) and found["epoch"]>0,found
        return found

    def release(self,record,*,deliver_superseded=False):
        assert record["phase"] in self.held and TICKET.fullmatch(record["ticket"])
        ticket=record["ticket"]
        atomic_json(self.path/f"release-{ticket}.json",
                    {"ticket":ticket,"deliver_superseded":deliver_superseded},new_only=True)

    def get_state(self,check,condition=lambda s:True):
        def check_condition():
            state=read_json(self.path/"state.json")
            if state and condition(state):
                assert state.get("mode") in ("paged","continuous"),state
                assert state.get("status") in ("planning","ready","active","compatibility"),state
                assert isinstance(state.get("epoch"),int) and state["epoch"]>0,state
                assert isinstance(state.get("frame"),int) and state["frame"]>0,state
                return state
            return None
        return until("controller state",check_condition,check=check)

    def seek(self,request,byte):
        assert TICKET.fullmatch(request) and isinstance(byte,int) and byte>=0
        atomic_json(self.path/f"seek-{request}.json",{"ticket":request,"source_byte":byte},new_only=True)
