"""Test the fixture and barrier tools without a Nomder process or graphical test."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from control import Control,atomic_json,read_json
from fixtures import check_one
from replay import App,compact


def barriers(folder):
    gates=Control(folder,["publish-plan","publish-anchor"])
    assert read_json(folder/"arm.json")["hold_once"]==["publish-anchor","publish-plan"]
    event={"phase":"publish-anchor","ticket":"a1","epoch":19,"source_byte":24576}
    atomic_json(folder/"arrived-publish-anchor.json",event)
    assert gates.arrival("publish-anchor",lambda:None)==event
    gates.release(event,deliver_superseded=True)
    assert read_json(folder/"release-a1.json")["deliver_superseded"] is True
    try:
        gates.release(event)
    except AssertionError:
        pass
    else:
        raise AssertionError("test adapter accepted duplicate release")
    gates.seek("seek-case",57344)
    assert read_json(folder/"seek-seek-case.json")["source_byte"]==57344
    state={"mode":"paged","status":"planning","epoch":20,"frame":7,"last_discarded":"a1"}
    atomic_json(folder/"state.json",state)
    assert gates.get_state(lambda:None,lambda s:s.get("last_discarded")=="a1")==state


def rpc_sequences():
    fake="""
import json, sys
for row in sys.stdin:
    req=json.loads(row)
    print("tooling-debug-text",flush=True)
    res={"jsonrpc":"2.0","id":req["id"],"result":{"proof":req["method"]}}
    print(json.dumps(res),flush=True)
"""
    p=subprocess.Popen([sys.executable,"-c",fake],stdin=subprocess.PIPE,stdout=subprocess.PIPE,bufsize=0)
    try:
        probe=App.__new__(App)
        probe.process=p;probe.seq=0;probe.data=bytearray()
        assert probe.rpc("hello")["proof"]=="hello"
        assert probe.rpc("find",{"key":"arbitrary-synthetic"})["proof"]=="find"
    finally:
        p.stdin.close()
        p.stdout.close()
        p.wait(timeout=5)


def main(fixture_dir):
    docs=json.loads((fixture_dir/"manifest.json").read_text())
    assert len(docs)==3
    for record in docs.values():
        check_one(fixture_dir/record["name"],record)
    with tempfile.TemporaryDirectory(prefix="nomder-test-control-self") as folder:
        barriers(Path(folder)/"test")
    rpc_sequences()
    assert compact("Orchard  ALPHA \n FIRST")=="ORCHARDALPHAFIRST"
    print("PASS: three non-sparse fixtures and original byte/seam hashes; ordered barrier and stale ticket wiring; local RPC synthetic reply framing")
    print("NO GUI RUN: evidence above does not establish any app behavior")


if __name__=="__main__":
    main(Path(sys.argv[1]))
