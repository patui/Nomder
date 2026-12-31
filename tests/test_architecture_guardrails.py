#!/usr/bin/env python3
"""Independent real Cargo/Git fixture matrix for the local guardrail entry point."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
GATE = ROOT / "scripts/architecture_guardrails.py"
CORE = "crates/nomder-core/Cargo.toml"
APP = "crates/nomder-app/Cargo.toml"
PLATFORM = "crates/nomder-platform/Cargo.toml"
STATE = "crates/nomder-app/src/main.rs"
LEGACY = "crates/nomder-core/src/legacy.rs"
POLICY = "scripts/architecture_guardrails.json"
RUNE_ROW = "crates/rune-fixture/src/lib.rs"
TABLE_NEW = "crates/rune-markdown/src/blocks/table_source.rs"
BORDER_ROW = "crates/rune-kit-core/src/markdown/table/rows.rs"
FIND_ROW = "crates/rune-kit-core/src/markdown/highlight.rs"
ENV = {**os.environ, "GIT_AUTHOR_NAME": "Nomder fixture", "GIT_AUTHOR_EMAIL": "fixture@example.invalid",
       "GIT_COMMITTER_NAME": "Nomder fixture", "GIT_COMMITTER_EMAIL": "fixture@example.invalid",
       "CARGO_NET_OFFLINE": "true", "GIT_OPTIONAL_LOCKS": "0"}


def call(root, *args, check=True):
    p = subprocess.run(args,cwd=root,env=ENV,capture_output=True,text=True,timeout=90)
    if check and p.returncode:
        raise RuntimeError((args,p.returncode,p.stderr,p.stdout))
    return p


def write(root, name, contents):
    p = root / name
    p.parent.mkdir(parents=True,exist_ok=True)
    p.write_text(contents,encoding="utf-8",newline="\n")
    return p


def append(root, name, contents):
    p = root/name
    return write(root, name, p.read_text(encoding="utf-8")+contents)


def init(root):
    call(root,"git","init","-q")
    call(root,"git","config","core.autocrlf","false")
    call(root,"git","config","commit.gpgsign","false")


def commit(root, msg):
    call(root,"git","add","--all")
    call(root,"git","commit","-qm",msg)
    return call(root,"git","rev-parse","HEAD").stdout.strip()


def blob(data):
    data = data.encode("utf-8")
    return hashlib.sha1(f"blob {len(data)}\0".encode()+data).hexdigest()


def patch(path, before, after):
    old = blob(before) if before is not None else "0"*40
    new = blob(after)
    return (f"diff --git a/{path} b/{path}\n"
            f"index {old}..{new} 100644\n"
            f"--- {'a/'+path if before is not None else '/dev/null'}\n"
            f"+++ b/{path}\n"
            f"@@ -{'1' if before is not None else '0,0'} +1 @@\n"
            + ("-"+before if before is not None else "")
            + "+"+after)


def manifest(name):
    return f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2024"\n'


def make_package(root, directory, name):
    write(root,f"{directory}/Cargo.toml",manifest(name))
    write(root,f"{directory}/src/lib.rs","pub fn fixture() {}\n")


def make_fixture(root):
    """Minimal authentic path dependency repo; uses the actual product build.rs."""
    init(root)
    write(root,".gitignore","/deps/rune/\n/target/\n")
    # The toolchain file matches the parent project, to exercise installed-tools logic.
    shutil.copyfile(ROOT/"rust-toolchain.toml",root/"rust-toolchain.toml")
    write(root,"Cargo.toml",'[workspace]\nmembers=["crates/nomder-app","crates/nomder-core","crates/nomder-platform"]\nexclude=["deps/rune"]\nresolver="3"\n')
    make_package(root,"crates/nomder-core","nomder-core")
    make_package(root,"crates/nomder-platform","nomder-platform")
    write(root,APP,manifest("nomder")+'''
[dependencies]
core_alias = { package = "nomder-core", path = "../nomder-core" }
rune_alias = { package = "rune-fixture", path = "../../deps/rune/crates/rune-fixture" }
[target.'cfg(target_os = "windows")'.dependencies]
platform_alias = { package = "nomder-platform", path = "../nomder-platform" }
[dev-dependencies]
nomder-platform = { path = "../nomder-platform" }
''')
    write(root,STATE,"struct State { current: u32, cluster: Cluster }\n"
          "struct Cluster { x: u8, y: u8 }\nstruct Document { point: usize }\nfn main() {}\n")
    write(root,LEGACY,"// legacy\n"*45)
    # A pre-existing unanchored prefix family (4 files) for the folder-shape ratchet.
    for suffix in "abcd":
        write(root,f"crates/nomder-core/src/fam_{suffix}.rs","pub fn fixture() {}")
    for source in ("build.rs","build_support.rs"):
        shutil.copyfile(ROOT/"crates/nomder-app"/source,root/"crates/nomder-app"/source)

    # A real local Git dependency with a real pinned HEAD and postimage hashes.
    # Tiny table overlay includes the original build verifier's required new file.
    rune=root/"deps/rune"
    rune.mkdir(parents=True)
    init(rune)
    write(rune,"Cargo.toml",'[workspace]\nmembers=["crates/rune-fixture"]\nresolver="3"\n')
    make_package(rune,"crates/rune-fixture","rune-fixture")
    pristine, middle, final = "pub fn before() {}\n","pub fn middle() {}\n","pub fn after() {}\n"
    write(rune,RUNE_ROW,pristine)
    border_before = "pub const DRAW_BORDER: bool = false;\n"
    border_after = "pub const DRAW_BORDER: bool = true;\n"
    write(rune,BORDER_ROW,border_before)
    find_before = "pub const INDEXED_FIND: bool = false;\n"
    find_after = "pub const INDEXED_FIND: bool = true;\n"
    write(rune,FIND_ROW,find_before)
    pin=commit(rune,"pin fake local dependency")
    write(rune,RUNE_ROW,final)
    new_text="pub fn table_source() {}\n"
    write(rune,TABLE_NEW,new_text)
    write(root,"patches/fixture.patch",patch(RUNE_ROW,pristine,middle))
    write(root,"patches/rune-table-structure.patch",patch(RUNE_ROW,middle,final)+patch(TABLE_NEW,None,new_text))
    # Copies satisfy the real build verifier's referenced file existence contract;
    # these product-specific overlays do not target this synthetic minimal dependency.
    for name in ("rune-preview-empty-table-cells.patch","rune-preview-image-placement.patch"):
        shutil.copyfile(ROOT/"patches"/name,root/"patches"/name)
    write(root,"patches/rune.lock",f"{pin}\nfixture.patch\t{RUNE_ROW}\t{blob(pristine)}\t{blob(middle)}\n")
    write(root,"patches/rune-table-structure.lock",
          f"{RUNE_ROW}\t{blob(middle)}\t{blob(final)}\n{TABLE_NEW}\tabsent\t{blob(new_text)}\n")
    # rows.rs comes from the pinned tree. Apply a miniature final overlay so the
    # real build verifier sees the same patch / lock / worktree relationship.
    border_patch = write(root, "patches/rune-preview-table-borders.patch",
                         patch(BORDER_ROW, border_before, border_after))
    write(root, "patches/rune-preview-table-borders.lock",
          f"{BORDER_ROW}\t{blob(border_before)}\t{blob(border_after)}\n")
    call(rune, "git", "apply", "--whitespace=error", str(border_patch))
    find_patch = write(root, "patches/rune-find-highlight-index.patch",
                       patch(FIND_ROW, find_before, find_after))
    write(root, "patches/rune-find-highlight-index.lock",
          f"{FIND_ROW}\t{blob(find_before)}\t{blob(find_after)}\n")
    call(rune, "git", "apply", "--whitespace=error", str(find_patch))
    # Cargo real metadata needs no external network; produce the tiny local lock.
    call(root,"cargo","generate-lockfile","--offline")
    initial=commit(root,"fixture before guardrail policy")
    policy={
        "schema":1,"initial_commit":initial,
        "members":{APP:{"name":"nomder","layer":"app"},CORE:{"name":"nomder-core","layer":"core"},PLATFORM:{"name":"nomder-platform","layer":"platform"}},
        "file_budgets":{"warn":20,"max":40,"legacy":{LEGACY:45}},
        "state_roots":{"State":{"direct":2,"expanded":3},"Document":{"direct":1,"expanded":1}},
        "state_records":{"State":{"file":STATE,"name":"State","expand":{"cluster":"Cluster"}},
                         "Cluster":{"file":STATE,"name":"Cluster","expand":{}},
                         "Document":{"file":STATE,"name":"Document","expand":{}}},
    }
    write(root,POLICY,json.dumps(policy,indent=2)+"\n")
    baseline=commit(root,"fixture approved limits")
    return initial,baseline


class GuardTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.template=tempfile.TemporaryDirectory(prefix="nomder-guard-template-")
        cls.template_root=Path(cls.template.name)
        cls.initial,cls.baseline=make_fixture(cls.template_root)

    @classmethod
    def tearDownClass(cls):
        cls.template.cleanup()

    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory(prefix="nomder-guard-case-")
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)/"checkout with spaces"
        shutil.copytree(self.template_root,self.root)

    def go(self,*args):
        proc=call(self.root,sys.executable,"-B",str(GATE),"--root",str(self.root),
                  "--base",self.baseline,*args,check=False)
        return proc.returncode,proc.stdout+"\n"+proc.stderr

    def expect(self,code,needle,*args):
        observed,out=self.go(*args)
        self.assertEqual(observed,code,out)
        self.assertIn(needle,out)
        self.assertIn("architecture guardrails: "+("PASS" if code==0 else "FAIL"),out)
        return out

    def mutate_policy(self, edit):
        p=json.loads((self.root/POLICY).read_text())
        edit(p)
        write(self.root,POLICY,json.dumps(p,indent=2)+"\n")

    def test_real_cargo_alias_target_dev_and_rune_verifier(self):
        out=self.expect(0,"PASS [rune-verifier]")
        self.assertIn("nomder -> nomder-core (as core_alias)",out)
        self.assertIn('cfg(target_os = "windows")',out)
        self.assertIn("INFO [dev-edge]",out)
        self.assertFalse((self.root/"target").exists())

    def test_missing_baseline_fails_loudly(self):
        self.expect(2,"trusted baseline", "--base","missing-ref")

    def test_initial_adoption_required_and_real(self):
        self.expect(2,"initial adoption requires","--base",self.initial)
        self.expect(0,"explicit initial policy adoption","--base",self.initial,"--initial-baseline",self.initial)

    def test_reverse_normal_cycle(self):
        append(self.root,CORE,'\n[dependencies]\nback = {package="nomder",path="../nomder-app"}\n')
        out=self.expect(1,"forbidden reverse/same-layer")
        self.assertIn("FAIL [cycle]",out)
        self.assertIn("nomder -> nomder-core -> nomder",out)
        self.assertIn("(as back)",out)

    def test_reverse_build_edge_for_inactive_target(self):
        append(self.root,CORE,'\n[target.\'cfg(target_os = "windows")\'.build-dependencies]\nnomder-platform={path="../nomder-platform"}\n')
        out=self.expect(1,"forbidden reverse/same-layer")
        self.assertIn('[build; cfg(target_os = "windows")]',out)

    def test_dev_cycle_preserved(self):
        append(self.root,CORE,'\n[dev-dependencies]\nback={package="nomder",path="../nomder-app"}\n')
        out=self.expect(0,"INFO [dev-edge] nomder-core -> nomder (as back)")
        self.assertNotIn("FAIL [cycle]",out)

    def test_core_rune_dependency_rejected(self):
        append(self.root,CORE,'\n[dependencies]\nborrowed={package="rune-fixture",path="../../deps/rune/crates/rune-fixture"}\n')
        self.expect(1,"nomder-core is independent")

    def test_registry_rune_provider_rejected(self):
        p=self.root/APP
        write(self.root,APP,p.read_text().replace('path = "../../deps/rune/crates/rune-fixture"','version = "0.1"'))
        self.expect(1,"FAIL [rune-source]")

    def test_unregistered_untracked_manifest(self):
        make_package(self.root,"crates/orphan","orphan")
        self.expect(1,"crates/orphan/Cargo.toml is first-party but not registered")

    def test_registered_member_without_policy(self):
        make_package(self.root,"crates/new","new")
        p=self.root/"Cargo.toml"
        write(self.root,"Cargo.toml",p.read_text().replace('"crates/nomder-platform"]','"crates/nomder-platform","crates/new"]'))
        self.expect(1,"crates/new/Cargo.toml has no approved layer")

    def test_existing_member_layer_cannot_be_reclassified_silently(self):
        self.mutate_policy(lambda p:p["members"][CORE].update(layer="platform"))
        self.expect(1,"approved package identity/layer changed")

    def test_wrong_rune_head(self):
        rune=self.root/"deps/rune"
        write(rune,"another.txt","different commit\n")
        call(rune,"git","add","another.txt")
        call(rune,"git","commit","-qm","different revision")
        self.expect(1,"FAIL [rune-pin] deps/rune HEAD=")

    def test_actual_build_verifier_rejects_corrupt_blob(self):
        append(self.root/"deps/rune",RUNE_ROW,"// corrupt postimage\n")
        out=self.expect(1,"FAIL [rune-verifier] existing build.rs verifier exited")
        self.assertIn("Nomder's Rune patches are missing or different",out)
        self.assertIn("last announced target: deps/rune/"+RUNE_ROW,out)
        self.assertNotIn("PASS [rune-verifier]",out)

    def test_actual_build_verifier_rejects_corrupt_border_postimage(self):
        append(self.root/"deps/rune", BORDER_ROW, "// corrupt border postimage\n")
        out = self.expect(1, "FAIL [rune-verifier] existing build.rs verifier exited")
        self.assertIn("last announced target: deps/rune/" + BORDER_ROW, out)
        self.assertIn("Nomder's Rune patches are missing or different", out)
        self.assertNotIn("PASS [rune-verifier]", out)

    def test_overlay_chain_mismatch(self):
        p=self.root/"patches/rune-table-structure.lock"
        rows=p.read_text().splitlines()
        p0=rows[0].split("\t")
        p0[1]="1"*40
        write(self.root,"patches/rune-table-structure.lock","\t".join(p0)+"\n"+"\n".join(rows[1:])+"\n")
        self.expect(1,"preimage "+("1"*40)+" != base lock postimage")

    def test_pristine_hash_mismatch(self):
        p=self.root/"patches/rune.lock"
        pin,row=p.read_text().splitlines()
        fields=row.split("\t");fields[2]="1"*40
        write(self.root,"patches/rune.lock",pin+"\n"+"\t".join(fields)+"\n")
        self.expect(1,"pinned tree is")

    def test_duplicate_patch_row(self):
        p=self.root/"patches/rune.lock"
        append(self.root,"patches/rune.lock",p.read_text().splitlines()[1]+"\n")
        self.expect(1,"invalid/duplicate patch row")

    def test_patch_diff_index_mismatch(self):
        p=self.root/"patches/fixture.patch"
        text=p.read_text().replace(blob("pub fn before() {}\n"),"2"*40)
        write(self.root,"patches/fixture.patch",text)
        self.expect(1,"diff index does not match declared pre/postimage")

    def test_missing_patch(self):
        (self.root/"patches/fixture.patch").unlink()
        self.expect(1,"missing patches/fixture.patch")

    def test_path_escape(self):
        p=self.root/"patches/rune.lock"
        write(self.root,"patches/rune.lock",p.read_text().replace(RUNE_ROW,"crates/rune-fixture/../../escape.rs"))
        self.expect(2,"invalid repository-relative path")

    def test_new_oversized_production_file(self):
        write(self.root,"crates/nomder-core/src/big.rs","// oversized\n"*41)
        self.expect(1,"big.rs: 41 lines > 40")

    def test_legacy_increase(self):
        append(self.root,LEGACY,"// growth\n")
        self.expect(1,"legacy.rs: 46 lines > 45")

    def test_policy_legacy_cap_cannot_rise(self):
        self.mutate_policy(lambda p:p["file_budgets"]["legacy"].update({LEGACY:46}))
        self.expect(1,"new or increased legacy exception")

    def test_policy_threshold_cannot_rise(self):
        self.mutate_policy(lambda p:p["file_budgets"].update(max=41))
        self.expect(1,"file max ceiling increased")

    def test_legacy_tightens_without_forbidding_small_edits(self):
        write(self.root,LEGACY,"// reduced\n"*44)
        self.mutate_policy(lambda p:p["file_budgets"]["legacy"].update({LEGACY:44}))
        self.expect(0,"PASS [size]")

    def test_warn_and_conventional_rust_tests_pass(self):
        write(self.root,"crates/nomder-core/src/larger.rs","// review\n"*21)
        write(self.root,"crates/nomder-core/src/example_tests.rs","#[test]\nfn test() {}\n"+"// test coverage\n"*100)
        write(self.root,"tests/fixtures/isolated/Cargo.toml",manifest("generated-fixture"))
        out=self.expect(0,"WARN [size] crates/nomder-core/src/larger.rs: 21")
        self.assertNotIn("example_tests.rs:",out)
        self.assertNotIn("isolated/Cargo.toml",out)

    def test_new_direct_state_field(self):
        p=self.root/STATE
        write(self.root,STATE,p.read_text().replace("current: u32,","current: u32, extra: u64,"))
        self.expect(1,"State.direct: 3 named fields/slots > 2")

    def test_wrapper_growth_cannot_hide_new_state(self):
        p=self.root/STATE
        write(self.root,STATE,p.read_text().replace("y: u8","y: u8, z: u8"))
        self.expect(1,"State.expanded: 4 named fields/slots > 3")

    def test_legitimate_grouping_keeps_effective_count(self):
        p=self.root/STATE
        write(self.root,STATE,p.read_text().replace("current: u32, ","").replace("y: u8","y: u8, current: u32"))
        self.expect(0,"State: direct=1, explicit wrapper-expanded=3")

    def test_new_unclassified_local_wrapper(self):
        p=self.root/STATE
        write(self.root,STATE,p.read_text().replace("current: u32","current: Hidden")+"\nstruct Hidden { x: bool, y: bool }\n")
        self.expect(1,"FAIL [state-wrapper]")

    def test_qualified_new_local_wrapper(self):
        write(self.root,"crates/nomder-app/src/nested.rs","pub struct Hidden { x: bool, y: bool }\n")
        p=self.root/STATE
        write(self.root,STATE,"mod nested;\n"+p.read_text().replace("current: u32","current: crate::nested::Hidden"))
        self.expect(1,"introduces local named record")

    def test_bare_imported_record_review_not_pseudo_ast(self):
        write(self.root,"crates/nomder-app/src/nested.rs","pub struct Hidden { x: bool, y: bool }\n")
        p=self.root/STATE
        write(self.root,STATE,"mod nested; use nested::Hidden;\n"+p.read_text().replace("current: u32","current: Hidden"))
        self.expect(0,"may refer to imported/ambiguous local record")

    def test_dropping_wrapper_expansion_cannot_hide_fields(self):
        self.mutate_policy(lambda p:p["state_records"]["State"].update(expand={}))
        self.expect(1,"unchanged owned record may not drop/replace")

    def test_raising_state_ceiling_is_rejected(self):
        self.mutate_policy(lambda p:p["state_roots"]["State"].update(expanded=4))
        self.expect(1,"State.expanded increased 3 -> 4")

    def test_named_record_lexical_boundaries(self):
        h=runpy.run_path(str(GATE))
        parse=h["named_fields"]
        code=r'''// struct State { wrong: u8 }
#[doc = r#"braces } and // are literal"#]
pub(crate) struct State<'a> {
    #[cfg(any(windows,test))]
    pub(super) first: Option<(u32, Vec<Result<&'a str,u8>>)>,
    /* nested /* ,{} */ comment */
    callback: fn(u32, u8) -> Box<Vec<u8>>,
    bytes: [u8; { 2 }],
}
'''
        self.assertEqual(list(parse(code,"State")),["first","callback","bytes"])
        with self.assertRaisesRegex(h["GateError"],"must use named fields"):
            parse("struct State(u32);","State")


SHAPE = {"warn": 40, "max": 60, "legacy": {"crates/nomder-core/src/fam_*": 4}}


class FolderShapeAndStderrTests(GuardTests):
    def shape_policy(self, edit=None):
        def apply(p):
            p["folder_shape"] = json.loads(json.dumps(SHAPE))
            if edit:
                edit(p["folder_shape"])
        self.mutate_policy(apply)

    def test_folder_shape_introduction_records_baseline_families(self):
        self.shape_policy()
        out = self.expect(0, "PASS [folder-shape] 1 prefix families")
        self.assertIn("WARN [folder-shape] crates/nomder-core/src/fam_*: 4 files (prefix family; legacy exception, ceiling 4)", out)

    def test_prefix_family_below_threshold_passes(self):
        write(self.root, "crates/nomder-core/src/pair_a.rs", "pub fn a() {}\n")
        write(self.root, "crates/nomder-core/src/pair_b.rs", "pub fn b() {}\n")
        write(self.root, "crates/nomder-core/src/pair_a_tests.rs", "#[test]\nfn t() {}\n")
        self.shape_policy()
        out = self.expect(0, "PASS [folder-shape]")
        self.assertNotIn("pair_*", out)

    def test_new_unanchored_prefix_family_fails(self):
        for suffix in "abc":
            write(self.root, f"crates/nomder-app/src/live_{suffix}.rs", "pub fn fixture() {}\n")
        self.shape_policy()
        self.expect(1, "crates/nomder-app/src/live_*: 3 files (prefix family; move into crates/nomder-app/src/live/")

    def test_new_anchored_prefix_family_fails(self):
        write(self.root, "crates/nomder-app/src/settings.rs", "pub fn fixture() {}\n")
        for suffix in "ab":
            write(self.root, f"crates/nomder-app/src/settings_{suffix}.rs", "pub fn fixture() {}\n")
        self.shape_policy()
        self.expect(1, "crates/nomder-app/src/settings_*: 2 files (prefix family")

    def test_prefix_family_growth_beyond_exception_fails(self):
        write(self.root, "crates/nomder-core/src/fam_e.rs", "pub fn fixture() {}\n")
        self.shape_policy()
        self.expect(1, "crates/nomder-core/src/fam_*: 5 files > exception ceiling 4")

    def test_prefix_family_exception_shrink_warns_then_stale_fails(self):
        (self.root / "crates/nomder-core/src/fam_d.rs").unlink()
        self.shape_policy()
        self.expect(0, "crates/nomder-core/src/fam_*: shrank to 3; tighten recorded exception ceiling 4")
        self.shape_policy(lambda f: f["legacy"].update({"crates/nomder-core/src/fam_*": 3}))
        self.expect(0, "PASS [folder-shape]")
        for suffix in "bc":
            (self.root / f"crates/nomder-core/src/fam_{suffix}.rs").unlink()
        self.shape_policy(lambda f: f["legacy"].update({"crates/nomder-core/src/fam_*": 3}))
        self.expect(1, "stale exception crates/nomder-core/src/fam_*")

    def test_initial_exception_cannot_exceed_baseline_or_invent_family(self):
        self.shape_policy(lambda f: f["legacy"].update({"crates/nomder-core/src/fam_*": 5}))
        self.expect(1, "initial folder_shape exception 5 > baseline 4")
        self.shape_policy(lambda f: f["legacy"].update({"crates/nomder-app/src/new_*": 3}))
        self.expect(1, "crates/nomder-app/src/new_*: initial folder_shape exception was not a violation")

    def committed_shape_baseline(self):
        self.shape_policy()
        return commit(self.root, "folder-shape policy adopted")

    def test_exception_cannot_be_added_or_raised_after_adoption(self):
        base = self.committed_shape_baseline()
        self.shape_policy(lambda f: f["legacy"].update({"crates/nomder-core/src/fam_*": 5}))
        self.expect(1, "new or increased folder_shape exception 5", "--base", base)
        for suffix in "abc":
            write(self.root, f"crates/nomder-app/src/live_{suffix}.rs", "pub fn fixture() {}\n")
        self.shape_policy(lambda f: f["legacy"].update({"crates/nomder-app/src/live_*": 3}))
        self.expect(1, "crates/nomder-app/src/live_*: new or increased folder_shape exception 3", "--base", base)
        self.shape_policy(lambda f: f.update(max=61))
        self.expect(1, "folder_shape max increased 60 -> 61", "--base", base)
        self.mutate_policy(lambda p: p.pop("folder_shape"))
        self.expect(1, "folder_shape policy was removed", "--base", base)

    def wide(self, folder, count):
        for i in range(count):
            write(self.root, f"{folder}/wide{i:03}.rs", "pub fn fixture() {}\n")

    def test_folder_breadth_warning_and_error(self):
        self.shape_policy()
        # crates/nomder-app/src holds main.rs plus the added files.
        self.wide("crates/nomder-app/src", 40)
        self.expect(0, "WARN [folder-shape] crates/nomder-app/src/: 41 production files (folder breadth, soft limit 40")
        self.wide("crates/nomder-app/src", 59)
        self.expect(0, "WARN [folder-shape] crates/nomder-app/src/: 60 production files")
        self.wide("crates/nomder-app/src", 60)
        self.expect(1, "crates/nomder-app/src/: 61 files (folder breadth")

    def test_raw_eprintln_in_gui_code_fails_but_tests_are_exempt(self):
        self.shape_policy()
        write(self.root, "crates/nomder-app/src/diag_user.rs",
              'pub fn f() {\n    // eprintln!("comment")\n    let s = "eprintln!(\\"text\\")";\n}\n'
              '#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { eprintln!("measure"); }\n}\n')
        write(self.root, "crates/nomder-app/src/diag_tests.rs", '#[test]\nfn t() { eprintln!("x"); }\n')
        self.expect(0, "PASS [stderr-safety]")
        append(self.root, "crates/nomder-app/src/diag_user.rs", 'pub fn g() { eprintln!("boom"); }\n')
        self.expect(1, "crates/nomder-app/src/diag_user.rs: raw eprintln! in GUI code")


if __name__ == "__main__":
    unittest.main(verbosity=2)
