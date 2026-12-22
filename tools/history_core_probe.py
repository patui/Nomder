#!/usr/bin/env python3
"""Small isolated Linux check; not a substitute for cargo test or App interaction acceptance."""
import os, pathlib, subprocess, tempfile
root=pathlib.Path(__file__).resolve().parents[1]
real=root/'crates/nomder-core/src'
src=(real/'recent.rs').read_text()
helpers=src[src.index('#[cfg(windows)]\npub(crate) fn encode_path'):src.index('#[cfg(test)]')]
with tempfile.TemporaryDirectory(prefix="nomder-history-probe-") as temp:
    p=pathlib.Path(temp); test=p/'probe.rs'
    test.write_text('extern crate self as nomder_core;\nmod recent { use std::path::{Path,PathBuf};\n'+helpers+'}\n#[path="'+str(real/'history/mod.rs')+'"] pub mod history;\n#[path="'+str(root/'crates/nomder-app/src/workspace/local_history/service.rs')+'"] mod service;\n')
    subprocess.run([os.environ.get('RUSTC','rustc'),'--edition=2024','--test','-A','dead_code','-C','debuginfo=0',str(test),'-o',str(p/'suite')],check=True)
    subprocess.run([str(p/'suite'),'--test-threads=1'],cwd=temp,check=True)
