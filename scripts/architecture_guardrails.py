#!/usr/bin/env python3
"""Read-only, local Nomder architecture gate; no Cargo package compilation."""
from __future__ import annotations

import argparse
from collections import defaultdict
from dataclasses import dataclass, field
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

POLICY = "scripts/architecture_guardrails.json"
PIN = "patches/rune.lock"
TABLE_LOCK = "patches/rune-table-structure.lock"
FIND_LOCK = "patches/rune-find-highlight-index.lock"
GUARD_APP = "crates/nomder-app"
IGNORED_TOP = {".git", "deps", "target", "dist"}
SHA = re.compile(r"[0-9a-f]{40}\Z")
NAME = re.compile(r"(?:r#)?[A-Za-z_][A-Za-z_0-9]*\Z")
IDENT = re.compile(r"(?:r#)?[A-Za-z_][A-Za-z0-9_]*")
RAW = re.compile(r'(?:br|cr|r)(#*)"')
CHAR = re.compile(r"(?:b)?'(?:[^'\\\n]|\\(?:u\{[0-9A-Fa-f_]+\}|x[0-9A-Fa-f]{2}|.))'")


class GateError(Exception):
    """An unavailable input/tool or an invalid policy; never a pass."""


@dataclass
class Results:
    failures: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    passes: list[str] = field(default_factory=list)
    observations: list[str] = field(default_factory=list)

    def info(self, rule: str, message: str) -> None:
        self.observations.append(f"[{rule}] {message}")

    def fail(self, rule: str, message: str) -> None:
        self.failures.append(f"[{rule}] {message}")

    def warn(self, rule: str, message: str) -> None:
        self.warnings.append(f"[{rule}] {message}")

    def ok(self, rule: str, message: str) -> None:
        self.passes.append(f"[{rule}] {message}")


def run(cmd, cwd: Path, *, env=None, timeout=60, required=True):
    try:
        completed = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True,
                                   timeout=timeout, check=False)
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise GateError(f"{cmd[0]}: {exc}") from exc
    if required and completed.returncode:
        stderr = completed.stderr.decode("utf-8", "replace").strip()
        raise GateError(f"{cmd[0]} exited {completed.returncode}: {stderr}")
    return completed


def git(root, *args, required=True):
    return run(["git", "-C", str(root), *args], root, required=required,
               env={**os.environ, "GIT_OPTIONAL_LOCKS": "0"})


def path_under(root: Path, relative: str) -> Path:
    """Require normalized first-party POSIX paths and no symlink escape."""
    p = PurePosixPath(relative)
    if (not relative or "\\" in relative or ":" in relative or p.is_absolute()
            or p.as_posix() != relative or any(part in {".", ".."} for part in p.parts)):
        raise GateError(f"invalid repository-relative path {relative!r}")
    root = root.resolve()
    destination = root.joinpath(*p.parts)
    if not destination.resolve().is_relative_to(root):
        raise GateError(f"path escapes checkout: {relative}")
    return destination


def first_party(relative: str) -> bool:
    parts = PurePosixPath(relative).parts
    return bool(parts and parts[0] not in IGNORED_TOP
                and parts[:2] != ("tests", "fixtures")
                and "generated" not in parts and "target" not in parts)


def work_paths(root: Path) -> set[str]:
    data = git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard").stdout
    return {p for p in data.decode("utf-8").split("\0") if p and first_party(p)
            and path_under(root, p).is_file()}


def production_rust(relative: str) -> bool:
    # Dedicated Rust test modules remain unrestricted. Inline tests in a production file
    # count towards its physical size; there is no ban on tests or test attributes.
    parts = PurePosixPath(relative).parts
    if len(parts) < 3 or parts[0] not in {"crates", "apps", "features"}:
        return False
    if not relative.endswith(".rs") or "src" not in parts:
        return False
    return not ({"test", "tests", "test_util", "test_support"} & set(parts)
                or re.search(r"(?:^|/)(?:test|tests|test_util|test_support)\.rs$|(?:_tests?|test_cases)\.rs$", relative))


def read_json(data: bytes, name: str):
    try:
        return json.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise GateError(f"{name}: {exc}") from exc


def load_policy(data: bytes):
    p = read_json(data, POLICY)
    try:
        if p["schema"] != 1:
            raise ValueError("unsupported schema")
        if not SHA.fullmatch(p["initial_commit"]):
            raise ValueError("initial_commit must be an exact Git object id")
        members = p["members"]
        if not members:
            raise ValueError("members required")
        for path, member in members.items():
            if not path.endswith("/Cargo.toml") or not first_party(path):
                raise ValueError(f"invalid first-party member {path}")
            if not member["name"] or member["layer"] not in {"app", "platform", "core"}:
                raise ValueError(f"invalid layer/name for {path}")
        budgets = p["file_budgets"]
        if not 0 < budgets["warn"] <= budgets["max"]:
            raise ValueError("invalid file thresholds")
        for path, limit in budgets["legacy"].items():
            if not production_rust(path) or type(limit) is not int or limit <= budgets["max"]:
                raise ValueError(f"legacy exception must be an oversized production file: {path}")
        if "folder_shape" in p:
            validate_folder_shape(p["folder_shape"])
        records = p["state_records"]
        if not records or not p["state_roots"]:
            raise ValueError("state records and roots required")
        for key, record in records.items():
            if not record["file"].endswith(".rs") or not NAME.fullmatch(record["name"]):
                raise ValueError(f"invalid record {key}")
            if not isinstance(record["expand"], dict):
                raise ValueError(f"invalid expansion map {key}")
            if any(child not in records for child in record["expand"].values()):
                raise ValueError(f"unknown wrapper record under {key}")
        for key, ceiling in p["state_roots"].items():
            if key not in records or any(type(ceiling[k]) is not int or ceiling[k] < 1
                                        for k in ("direct", "expanded")):
                raise ValueError(f"invalid state ceiling {key}")
    except (KeyError, TypeError, ValueError, AttributeError) as exc:
        raise GateError(f"{POLICY}: {exc}") from exc
    return p


def installed_tools(root: Path) -> tuple[str, str]:
    """Use installed tools, not a rustup proxy that could auto-install a toolchain."""
    cargo = shutil.which("cargo")
    rustc = shutil.which("rustc")
    if not cargo or not rustc:
        raise GateError("Cargo and rustc are required; install the project's Rust toolchain explicitly.")
    toolchain = root / "rust-toolchain.toml"
    rustup = shutil.which("rustup")
    if rustup and toolchain.is_file():
        try:
            channel = tomllib.loads(toolchain.read_text(encoding="utf-8"))["toolchain"]["channel"]
        except (KeyError, ValueError, OSError) as exc:
            raise GateError(f"rust-toolchain.toml: {exc}") from exc
        # rustup toolchain list does not install a missing toolchain.
        lines = gitless_stdout(run([rustup, "toolchain", "list"], root)).splitlines()
        names = [line.split()[0] for line in lines if line.split()]
        available = [n for n in names if n == channel or n.startswith(channel + "-")]
        if not available:
            raise GateError(f"Rust toolchain {channel} is not installed; install explicitly, then retry (no automatic download).")
        # Resolve absolute executables from an already installed named toolchain.
        cargo = gitless_stdout(run([rustup, "which", "--toolchain", channel, "cargo"], root)).strip()
        rustc = gitless_stdout(run([rustup, "which", "--toolchain", channel, "rustc"], root)).strip()
    return cargo, rustc


def gitless_stdout(completed):
    return completed.stdout.decode("utf-8", "replace")


def metadata(root: Path, cargo: str, rustc: str):
    command = [cargo, "metadata", "--format-version", "1", "--no-deps",
               "--all-features", "--offline", "--locked"]
    with tempfile.TemporaryDirectory(prefix="nomder-guard-metadata-") as tmp:
        env = {**os.environ, "CARGO_NET_OFFLINE": "true", "RUSTC": rustc,
               "CARGO_TARGET_DIR": str(Path(tmp)/"target")}
        # No compilation is requested; avoid a caller's compiler wrappers anyway.
        for key in ("RUSTC_WRAPPER","RUSTC_WORKSPACE_WRAPPER"):
            env.pop(key,None)
        proc = run(command, root, required=False, env=env)
    if proc.returncode:
        raise GateError("cargo metadata failed (prepare the pinned dependencies explicitly if missing): "
                        + proc.stderr.decode("utf-8", "replace").strip())
    return read_json(proc.stdout, "cargo metadata")


def cycle_path(edges):
    """Return a concrete cycle from the union of normal/build declarations."""
    stack, active, seen = [], set(), set()

    def visit(node):
        if node in active:
            return stack[stack.index(node):] + [node]
        if node in seen:
            return None
        active.add(node)
        stack.append(node)
        for nxt in sorted(edges[node]):
            found = visit(nxt)
            if found:
                return found
        stack.pop()
        active.remove(node)
        seen.add(node)
        return None

    for node in sorted(edges):
        found = visit(node)
        if found:
            return found
    return None


def check_workspace(root: Path, paths: set[str], policy: dict, md: dict, result: Results):
    """Cargo's real declared workspace graph (not external dependency resolution)."""
    before_failures = len(result.failures)
    if Path(md["workspace_root"]).resolve() != root.resolve():
        raise GateError("cargo metadata returned a different workspace root")
    packages = {p["id"]: p for p in md["packages"]}
    rows = [packages.get(id_) for id_ in md["workspace_members"]]
    if any(row is None for row in rows):
        raise GateError("cargo metadata omitted a workspace package")
    rels = {}
    for pkg in rows:
        manifest = Path(pkg["manifest_path"]).resolve()
        if not manifest.is_relative_to(root.resolve()):
            result.fail("members", f"workspace package {pkg['name']} is outside this first-party checkout")
            continue
        relative = manifest.relative_to(root.resolve()).as_posix()
        if relative in rels:
            result.fail("members", f"duplicate workspace manifest {relative}")
        rels[relative] = pkg
    declared = {p for p in paths if p.endswith("/Cargo.toml")}
    actual = set(rels)
    known = set(policy["members"])
    for missing in sorted(declared - actual):
        result.fail("members", f"{missing} is first-party but not registered in Cargo workspace_members")
    for missing in sorted(actual - declared):
        result.fail("members", f"{missing} is in metadata but not a tracked/unignored first-party manifest")
    for missing in sorted(actual - known):
        result.fail("members", f"{missing} has no approved layer in {POLICY}")
    for stale in sorted(known - actual):
        result.fail("members", f"{stale} is in policy but is not a current Cargo workspace member")

    paths_to_members = {Path(p["manifest_path"]).resolve().parent: rel for rel, p in rels.items()}
    member_names = {p["name"] for p in rels.values()}
    edges = {p["name"]: set() for p in rels.values()}
    rank = {"core": 0, "platform": 1, "app": 2}
    relevant, dev = [], []
    for rel, pkg in sorted(rels.items()):
        layer = policy["members"].get(rel, {})
        if layer and layer["name"] != pkg["name"]:
            result.fail("members", f"{rel} package name {pkg['name']} != approved {layer['name']}")
        for dep in pkg["dependencies"]:
            name = dep["name"]  # Cargo resolves workspace inheritance and rename here.
            kind = dep["kind"] or "normal"
            target = dep.get("target") or "all targets"
            alias = f" (as {dep['rename']})" if dep.get("rename") else ""
            location = dep.get("path")
            subpath = Path(location).resolve() if location else None
            to = paths_to_members.get(subpath)
            edge = f"{pkg['name']} -> {name}{alias} [{kind}; {target}]"
            if name == "rune" or name.startswith("rune-"):
                expected = (root / "deps" / "rune" / "crates" / name).resolve()
                if subpath != expected or dep.get("source") is not None:
                    result.fail("rune-source", f"{rel}: {edge}; expected local deps/rune/crates/{name}, not a registry/git/alternate path")
                if layer.get("layer") == "core" and kind in {"normal", "build"}:
                    result.fail("layers", f"{rel}: {edge}; nomder-core is independent of the Rune app/renderer")
            if not to:
                # A registry package with a first-party name or a local non-member
                # cannot silently route around the workspace layer graph.
                if name in member_names or (subpath and not (name == "rune" or name.startswith("rune-"))):
                    result.fail("members", f"{rel}: {edge} must resolve to a registered local workspace member (only pinned Rune is vendored)")
                continue
            actual_name = rels[to]["name"]
            if name != actual_name:
                result.fail("members", f"{rel}: {edge} path identifies package {actual_name}, not {name}")
            if kind == "dev":
                dev.append(edge)
                continue
            if kind not in {"normal", "build"}:
                result.fail("members", f"{rel}: unexpected dependency kind {kind!r}")
                continue
            relevant.append(edge)
            edges[pkg["name"]].add(actual_name)
            dest_layer = policy["members"].get(to, {}).get("layer")
            if layer and dest_layer and rank[layer["layer"]] <= rank[dest_layer]:
                result.fail("layers", f"{rel}: forbidden reverse/same-layer edge {edge}; {layer['layer']} -> {dest_layer}")
    found = cycle_path(edges)
    if found:
        result.fail("cycle", " -> ".join(found) + " (normal/build union across target cfgs)")
    summary = result.ok if len(result.failures) == before_failures else result.info
    summary("metadata", f"{len(actual)} workspace members; checked all declared normal/build internal edges "
            f"({len(relevant)}); {len(dev)} dev-only declarations reported, not runtime cycles")
    for edge in sorted(relevant):
        result.info("declared-edge", edge)
    for edge in sorted(dev):
        result.info("dev-edge", edge)
    return rels


def check_rune_locks(root: Path, result: Results) -> set[str]:
    """Read the existing locks. The exact build.rs is the final blob authority."""
    before_failures = len(result.failures)
    lock = path_under(root, PIN).read_text(encoding="utf-8").splitlines()
    if not lock or not SHA.fullmatch(lock[0]):
        result.fail("rune-pin", f"{PIN} first line must be one exact 40-hex revision")
        return set()
    rune = root / "deps" / "rune"
    if not (rune / ".git").exists():
        result.fail("rune-pin", "deps/rune is not prepared; run bootstrap.sh --prepare-only or bootstrap.ps1 -PrepareOnly explicitly")
        return set()
    actual = gitless_stdout(git(rune, "rev-parse", "HEAD")).strip()
    if actual != lock[0]:
        result.fail("rune-pin", f"deps/rune HEAD={actual}; {PIN} requires {lock[0]}; no changes made")
    base, target_patches = {}, defaultdict(set)
    declared_hashes = {}
    for n, row in enumerate(lock[1:], 2):
        fields = row.split("\t")
        if len(fields) != 4:
            result.fail("rune-lock", f"{PIN}:{n}: expected patch, path, preimage, postimage")
            continue
        patch, path, before, after = fields
        if (not re.fullmatch(r"[A-Za-z0-9_.-]+\.patch", patch) or not path.startswith(("crates/rune-", "crates/rune/"))
                or not SHA.fullmatch(before) or not SHA.fullmatch(after) or before == after
                or path in base):
            result.fail("rune-lock", f"{PIN}:{n}: invalid/duplicate patch row for {path}")
            continue
        path_under(rune, path)
        if actual == lock[0]:
            pristine = git(rune, "rev-parse", f"HEAD:{path}", required=False)
            observed = gitless_stdout(pristine).strip() if not pristine.returncode else "absent"
            if observed != before:
                result.fail("rune-lock", f"{PIN}:{n}: {path} declares pristine {before}, pinned tree is {observed}")
        base[path] = after
        declared_hashes[patch,path] = (before,after)
        target_patches[patch].add(path)
    overlay = {}
    table = path_under(root, TABLE_LOCK).read_text(encoding="utf-8").splitlines()
    for n, row in enumerate(table, 1):
        fields = row.split("\t")
        if len(fields) != 3:
            result.fail("rune-lock", f"{TABLE_LOCK}:{n}: expected path, preimage, postimage")
            continue
        path, before, after = fields
        if (not path.startswith("crates/rune-") or (before != "absent" and not SHA.fullmatch(before))
                or not SHA.fullmatch(after) or before == after or path in overlay):
            result.fail("rune-lock", f"{TABLE_LOCK}:{n}: invalid/duplicate row for {path}")
            continue
        path_under(rune, path)
        if path in base and before != base[path]:
            result.fail("rune-lock", f"{TABLE_LOCK}:{n}: {path} preimage {before} != base lock postimage {base[path]}")
        overlay[path] = after
        declared_hashes["rune-table-structure.patch",path] = (before,after)
    if not base or not overlay:
        result.fail("rune-lock", "base and table-overlay locks must be nonempty")
    # Independent Find renderer overlay, against the prior table-final or pristine
    # blob. The build.rs verifier remains the authority for applied bytes/status.
    find_overlay = {}
    for n, row in enumerate(path_under(root, FIND_LOCK).read_text(encoding="utf-8").splitlines(), 1):
        fields = row.split("\t")
        if len(fields) != 3:
            result.fail("rune-lock", f"{FIND_LOCK}:{n}: expected path, preimage, postimage")
            continue
        path, before, after = fields
        if (not path.startswith("crates/rune-") or not path.endswith(".rs") or not SHA.fullmatch(before)
                or not SHA.fullmatch(after) or before == after or path in find_overlay):
            result.fail("rune-lock", f"{FIND_LOCK}:{n}: invalid/duplicate row for {path}")
            continue
        path_under(rune, path)
        prior = overlay.get(path) or base.get(path)
        if prior is None and actual == lock[0]:
            pristine = git(rune, "rev-parse", f"HEAD:{path}", required=False)
            prior = gitless_stdout(pristine).strip() if not pristine.returncode else "absent"
        if prior is not None and before != prior:
            result.fail("rune-lock", f"{FIND_LOCK}:{n}: {path} preimage {before} != prior blob {prior}")
        find_overlay[path] = after
        declared_hashes["rune-find-highlight-index.patch",path] = (before,after)
    if not find_overlay:
        result.fail("rune-lock", "Find highlight overlay lock must be nonempty")
    targets = set(base) | set(overlay) | set(find_overlay)
    target_patches["rune-table-structure.patch"].update(overlay)
    target_patches["rune-find-highlight-index.patch"].update(find_overlay)
    for patch, locked in sorted(target_patches.items()):
        f = path_under(root, "patches/" + patch)
        if not f.is_file():
            result.fail("rune-patch", f"missing {f.relative_to(root).as_posix()}")
            continue
        # Check target association without inventing another set of overlay blob pins.
        patch_text = f.read_text(encoding="utf-8")
        headers = list(re.finditer(r"^diff --git a/(\S+) b/\1\s*$", patch_text, re.M))
        paths = [header.group(1) for header in headers]
        for i, header in enumerate(headers):
            target = header.group(1)
            pair = declared_hashes.get((patch,target))
            if pair is None:
                continue  # overlapping follow-up blob is checked by the authoritative build.rs
            section = patch_text[header.end():headers[i+1].start() if i+1<len(headers) else len(patch_text)]
            obj = re.search(r"^index ([0-9a-f]+)\.\.([0-9a-f]+)(?: |$)", section, re.M)
            if obj:
                before,after = pair
                before = "0"*40 if before == "absent" else before
                if not before.startswith(obj.group(1)) or not after.startswith(obj.group(2)):
                    result.fail("rune-patch", f"patches/{patch}: {target} diff index does not match declared pre/postimage")
        missing = locked - set(paths)
        other = set(paths) - targets
        if missing or other or len(paths) != len(set(paths)):
            result.fail("rune-patch", f"patches/{patch}: missing locked targets {sorted(missing)}, "
                        f"unlocked targets {sorted(other)}, duplicate target={len(paths) != len(set(paths))}")
    # The existing verifier/bootstraps mention upgrade/follow-up patch files outside
    # the base/table manifests. Check referenced files exist, not an independent pin table.
    for path in ("bootstrap.sh", "bootstrap.ps1", GUARD_APP + "/build.rs"):
        f = root / path
        if not f.is_file():
            continue
        for patch in sorted(set(re.findall(r"patches[/\\]([A-Za-z0-9_.-]+\.patch)", f.read_text(encoding="utf-8")))):
            if not (root / "patches" / patch).is_file():
                result.fail("rune-patch", f"{path} references missing patches/{patch}")
    summary = result.ok if len(result.failures) == before_failures else result.info
    summary("rune-pin", f"lock revision {lock[0]}, {len(base)} base + {len(overlay)} table + {len(find_overlay)} Find overlay rows; final blobs delegated to build.rs")
    return targets


def rune_verifier(root, rustc, app, targets, result):
    """Compile/run only the actual std-only build script. No duplicated final hashes."""
    package = root / GUARD_APP
    source = package / "build.rs"
    if not source.is_file():
        result.fail("rune-verifier", f"missing {GUARD_APP}/build.rs")
        return
    with tempfile.TemporaryDirectory(prefix="nomder-guard-rune-") as tmp:
        exe = Path(tmp) / ("verify.exe" if os.name == "nt" else "verify")
        env = {**os.environ, "CARGO_MANIFEST_DIR": str(package),
               "CARGO_PKG_VERSION": app["version"], "GIT_OPTIONAL_LOCKS": "0",
               "CARGO_NET_OFFLINE": "true"}
        for key in ("CARGO_CFG_TARGET_OS", "CARGO_CFG_TARGET_ENV", "OUT_DIR"):
            env.pop(key, None)  # do not execute the native Windows resource-emission path
        compiled = run([rustc, "--edition=" + app["edition"], "--crate-name",
                        "nomder_guard_rune_verify", "build.rs", "-o", str(exe)],
                       package, env=env, timeout=120, required=False)
        if compiled.returncode:
            result.fail("rune-verifier", "the existing std-only build.rs could not compile: "
                        + compiled.stderr.decode("utf-8", "replace").strip())
            return
        execution = run([str(exe)], package, env=env, timeout=60, required=False)
        if execution.returncode:
            announced = [line for line in gitless_stdout(execution).splitlines()
                         if line.startswith("cargo:rerun-if-changed=../../deps/rune/")]
            last = announced[-1].removeprefix("cargo:rerun-if-changed=../../") if announced else "lock/preimage step"
            result.fail("rune-verifier", f"existing build.rs verifier exited {execution.returncode}; "
                        f"last announced target: {last}: " + execution.stderr.decode("utf-8", "replace").strip())
            return
        lines = set(gitless_stdout(execution).splitlines())
        expected = {"cargo:rerun-if-changed=../../" + PIN,
                    "cargo:rerun-if-changed=../../" + TABLE_LOCK,
                    "cargo:rerun-if-changed=../../" + FIND_LOCK}
        expected.update("cargo:rerun-if-changed=../../deps/rune/" + p for p in targets)
        # Ensures the verifier path really ran, rather than just compiling the script.
        if not expected.issubset(lines):
            result.fail("rune-verifier", "existing verifier did not emit all lock/target checks: "
                        + ", ".join(sorted(expected - lines)))
            return
        result.ok("rune-verifier", f"actual build.rs accepted {len(targets)} distinct final source targets; "
                  "only a temporary std-only Rust helper compiled (no Cargo/App/Rune package build)")


def field_tokens(text: str):
    """Small lexical scanner for the named-record shape checked below, not a Rust AST."""
    tokens = []
    i = 0
    N = len(text)
    while i < N:
        if text[i].isspace():
            i += 1
            continue
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = N if j < 0 else j + 1
            continue
        if text.startswith("/*", i):
            j, depth = i + 2, 1
            while j < N and depth:
                if text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            if depth:
                raise GateError("unterminated Rust block comment")
            i = j
            continue
        raw = RAW.match(text, i)
        if raw:
            end = '"' + raw.group(1)
            j = text.find(end, i + len(raw.group(0)))
            if j < 0:
                raise GateError("unterminated Rust raw string")
            tokens.append("<literal>")
            i = j + len(end)
            continue
        if text[i] == '"' or (text[i] in "bc" and i + 1 < N and text[i+1] == '"'):
            j = i + (1 if text[i] == '"' else 2)
            while j < N:
                if text[j] == '\\':
                    j += 2
                elif text[j] == '"':
                    break
                else:
                    j += 1
            if j >= N:
                raise GateError("unterminated Rust string")
            tokens.append("<literal>")
            i = j + 1
            continue
        # Char literal vs a Rust lifetime ('a, 'static, '_).
        char = CHAR.match(text, i)
        if char:
            tokens.append("<literal>")
            i += len(char.group(0))
            continue
        ident = IDENT.match(text, i)
        if ident:
            token = ident.group(0)
            tokens.append(token)
            i += len(token)
            continue
        for token in ("::", "->", "=>"):
            if text.startswith(token, i):
                tokens.append(token)
                i += len(token)
                break
        else:
            tokens.append(text[i])
            i += 1
    return tokens


def matching(tokens, start, *, angles=False):
    pairs = {"(": ")", "[": "]", "{": "}"}
    if angles:
        pairs["<"] = ">"
    stack = []
    for i in range(start, len(tokens)):
        token = tokens[i]
        if token in pairs:
            stack.append(pairs[token])
        elif token in pairs.values():
            if not stack or token != stack.pop():
                raise GateError("unbalanced delimiters in monitored Rust named record")
            if not stack:
                return i
    raise GateError("unterminated monitored Rust named record")


def named_fields(text: str, name: str):
    tokens = field_tokens(text)
    matches = [i for i in range(len(tokens)-1) if tokens[i:i+2] == ["struct", name]]
    if len(matches) != 1:
        raise GateError(f"expected exactly one named struct {name}, found {len(matches)}")
    i = matches[0] + 2
    if i < len(tokens) and tokens[i] == "<":
        i = matching(tokens, i, angles=True) + 1
    if i < len(tokens) and tokens[i] == "where":
        # Monitored product records currently have no where clauses. Reject rather
        # than pretend lexical parsing understands arbitrary const/type expressions.
        raise GateError(f"unsupported where clause on monitored struct {name}")
    if i >= len(tokens) or tokens[i] != "{":
        raise GateError(f"monitored struct {name} must use named fields")
    stop = matching(tokens, i)
    rows, row, j = [], [], i+1
    while j < stop:
        token = tokens[j]
        if token == ",":
            rows.append(row)
            row = []
        elif token in {"(", "[", "{", "<"}:
            end = matching(tokens, j, angles=True if token == "<" else False)
            row.extend(tokens[j:end+1])
            j = end
        else:
            row.append(token)
        j += 1
    if row:
        rows.append(row)
    result = {}
    for row in rows:
        if not row:
            continue
        while row[:2] == ["#", "["]:
            row = row[matching(row,1)+1:]
        if row and row[0] == "pub":
            row = row[1:]
            if row and row[0] == "(":
                row = row[matching(row,0)+1:]
        if len(row) < 3 or not NAME.fullmatch(row[0]) or row[1] != ":":
            raise GateError(f"unsupported field in {name}: {' '.join(row[:8])}")
        if row[0] in result:
            raise GateError(f"ambiguous cfg-conditional field {name}.{row[0]}; update the explicit structural policy")
        result[row[0]] = tuple(row[2:])
    return result


def type_paths(tokens):
    """Identifier paths visible in a field type, not semantic name resolution."""
    paths, i = [], 0
    while i < len(tokens):
        if not NAME.fullmatch(tokens[i]):
            i += 1
            continue
        path = [tokens[i]]
        i += 1
        while i+1 < len(tokens) and tokens[i] == "::" and NAME.fullmatch(tokens[i+1]):
            path.append(tokens[i+1])
            i += 2
        paths.append(path)
    return paths


def matches_record(typ, record):
    module = PurePosixPath(record["file"]).parts
    module = list(module[module.index("src")+1:]) if "src" in module else []
    if module:
        leaf = module.pop()
        if leaf not in {"mod.rs","lib.rs","main.rs"}:
            module.append(leaf.removesuffix(".rs"))
    for path in type_paths(typ):
        if path[-1] != record["name"]:
            continue
        prefix = path[:-1]
        if not prefix:
            return True  # an explicitly registered bare/re-exported name
        if prefix[0] == "crate":
            if prefix[1:] == module:
                return True
        else:
            while prefix and prefix[0] in {"super","self"}:
                prefix = prefix[1:]
            if not prefix or module[-len(prefix):] == prefix:
                return True
    return False


def state_measure(policy, read_text):
    measured = {}
    records = policy["state_records"]
    for key, record in records.items():
        try:
            measured[key] = named_fields(read_text(record["file"]), record["name"])
        except (GateError, OSError) as exc:
            raise GateError(f"{record['file']}:{record['name']}: {exc}") from exc

    def expanded(key, stack):
        if key in stack:
            raise GateError("cyclic record expansion: " + " -> ".join([*stack, key]))
        fields = measured[key]
        # Explicit wrapper expansion. One field holding a separate independently
        # budgeted lifecycle (e.g. Vec<Document>) is not counted twice.
        count = len(fields)
        for field_name, nested in records[key]["expand"].items():
            if field_name not in fields:
                raise GateError(f"state_records.{key}.expand.{field_name} does not exist")
            if not matches_record(fields[field_name],records[nested]):
                raise GateError(f"{key}.{field_name} type no longer names {records[nested]['file']}:{records[nested]['name']}")
            count += max(1, expanded(nested, [*stack,key])) - 1
        return count
    dims = {key: {"direct": len(measured[key]), "expanded": expanded(key, [])}
            for key in policy["state_roots"]}
    return measured, dims


def check_sizes(root, paths, policy, result):
    before_failures = len(result.failures)
    budgets = policy["file_budgets"]
    legacy = budgets["legacy"]
    covered = {p for p in paths if production_rust(p)}
    for missing in sorted(set(legacy) - covered):
        result.fail("size", f"stale exception for deleted/untracked {missing}; remove it")
    warn = 0
    for relative in sorted(covered):
        count = len(path_under(root,relative).read_text(encoding="utf-8").splitlines())
        ceiling = legacy.get(relative, budgets["max"])
        if count > ceiling:
            result.fail("size", f"{relative}: {count} lines > {ceiling} "
                        f"({'legacy ratchet' if relative in legacy else 'production ceiling'}); split/refactor instead of raising a cap")
        elif count > budgets["warn"]:
            warn += 1
            result.warn("size", f"{relative}: {count} lines (ceiling {ceiling})")
        if relative in legacy and count <= budgets["max"]:
            result.fail("size", f"{relative}: now {count} lines, remove stale legacy exception")
        elif relative in legacy and count < ceiling:
            result.warn("size", f"{relative}: shrank to {count}; tighten recorded legacy ceiling {ceiling}")
    summary = result.ok if len(result.failures) == before_failures else result.info
    summary("size", f"{len(covered)} production Rust files; {warn} size warnings; {len(legacy)} measured legacy ceilings")


def baseline(root, user_ref, initial, policy, result):
    before_failures = len(result.failures)
    resolved = git(root, "rev-parse", "--verify", "--end-of-options", user_ref + "^{commit}", required=False)
    if resolved.returncode:
        raise GateError(f"trusted baseline {user_ref!r} unavailable; fetch the integration branch explicitly, or specify an exact trusted commit with --base")
    base = gitless_stdout(resolved).strip()
    prior = git(root, "show", base + ":" + POLICY, required=False)
    if prior.returncode:
        if not initial:
            raise GateError(f"{user_ref} ({base}) has no {POLICY}. Fetch latest master; initial adoption requires --initial-baseline {policy['initial_commit']} explicitly.")
        init = gitless_stdout(git(root, "rev-parse", "--verify", "--end-of-options", initial + "^{commit}")).strip()
        if init != policy["initial_commit"]:
            raise GateError(f"initial baseline {init} != policy initial_commit {policy['initial_commit']}")
        if git(root, "merge-base", "--is-ancestor", init, base, required=False).returncode:
            raise GateError(f"initial baseline {init} is not a verified ancestor of {base}; fetch required history")
        # Initial exception list must be a non-expanded subset of actual original source.
        source_paths = {p for p in gitless_stdout(git(root, "ls-tree", "-r", "--name-only", init)).splitlines()
                        if production_rust(p)}
        for relative, ceiling in policy["file_budgets"]["legacy"].items():
            if relative not in source_paths:
                result.fail("baseline", f"initial legacy exception {relative} did not exist in {init}")
                continue
            count = len(gitless_stdout(git(root,"show",init+":"+relative)).splitlines())
            if ceiling > count:
                result.fail("baseline", f"{relative}: initial exception {ceiling} > original {count}")
        try:
            known_fields, dims = state_measure(policy, lambda path: gitless_stdout(git(root,"show",init+":"+path)))
            for key, current in dims.items():
                for metric,value in current.items():
                    if policy["state_roots"][key][metric] > value:
                        result.fail("baseline", f"{key}.{metric}: initial ceiling exceeds original {value}")
        except GateError as e:
            raise GateError(f"initial state baseline: {e}") from e
        result.warn("baseline", f"explicit initial policy adoption, checked against {init}; latest base {base}")
        return policy, init
    if initial:
        raise GateError("base already has a guardrail policy; --initial-baseline is for first adoption only")
    old = load_policy(prior.stdout)
    if old["initial_commit"] != policy["initial_commit"]:
        result.fail("baseline", "initial_commit cannot be changed")
    for manifest, before in old["members"].items():
        if manifest in policy["members"] and policy["members"][manifest] != before:
            result.fail("baseline", f"{manifest}: approved package identity/layer changed; architectural review required")
    previous, current = old["file_budgets"], policy["file_budgets"]
    for kind in ("warn","max"):
        if current[kind] > previous[kind]:
            result.fail("baseline", f"file {kind} ceiling increased {previous[kind]} -> {current[kind]}")
    for relative, count in current["legacy"].items():
        if relative not in previous["legacy"] or count > previous["legacy"][relative]:
            result.fail("baseline", f"{relative}: new or increased legacy exception {count} (previous {previous['legacy'].get(relative)})")
    for key, dims in old["state_roots"].items():
        if key not in policy["state_roots"]:
            result.fail("baseline", f"state root {key} was removed")
            continue
        for metric in ("direct", "expanded"):
            if policy["state_roots"][key][metric] > dims[metric]:
                result.fail("baseline", f"{key}.{metric} increased {dims[metric]} -> {policy['state_roots'][key][metric]}")
    summary = result.ok if len(result.failures) == before_failures else result.info
    summary("baseline", f"compared non-increasing ceilings to {user_ref} ({base})")
    return old, base


def check_state(root, paths, policy, old, base, result):
    fields, dims = state_measure(policy, lambda path: path_under(root,path).read_text(encoding="utf-8"))
    old_fields, _ = state_measure(old, lambda path: gitless_stdout(git(root,"show",base+":"+path)))
    for key, counts in dims.items():
        before_failures = len(result.failures)
        for metric, actual in counts.items():
            limit = policy["state_roots"][key][metric]
            if actual > limit:
                result.fail("state", f"{key}.{metric}: {actual} named fields/slots > {limit}; keep ownership separate")
        summary = result.ok if len(result.failures) == before_failures else result.info
        summary("state", f"{key}: direct={counts['direct']}, explicit wrapper-expanded={counts['expanded']} "
                f"(limits {policy['state_roots'][key]})")
    # If a monitored field is unchanged, removing its known expansion hides state.
    for key, record in old["state_records"].items():
        for field_name, nested in record["expand"].items():
            unchanged = field_name in fields.get(key,{}) and fields[key][field_name] == old_fields[key].get(field_name)
            if unchanged and policy["state_records"][key]["expand"].get(field_name) != nested:
                result.fail("state-wrapper", f"{key}.{field_name}: unchanged owned record may not drop/replace expansion {nested}")
        if key in policy["state_records"] and (record["file"],record["name"]) != (
                policy["state_records"][key]["file"],policy["state_records"][key]["name"]):
            result.fail("state-wrapper", f"record identity {key} changed; use explicit new record id and preserve the root's budget")
    # Detect new local-record-shaped field types conservatively; arbitrary aliases,
    # macros, trait objects, and nested opaque domain state require code review.
    # Check only new/changed types to avoid inventing a universal Rust type solver.
    local_declarations = defaultdict(set)
    for path in sorted(paths):
        if path.startswith(GUARD_APP+"/src/") and production_rust(path):
            tokens = field_tokens(path_under(root,path).read_text(encoding="utf-8"))
            for i,token in enumerate(tokens[:-1]):
                if token == "struct" and NAME.fullmatch(tokens[i+1]):
                    local_declarations[tokens[i+1]].add(path)
    external = {"std","core","alloc","nomder_core","rune","rune_kit","rune_sha","reqwest","tokio","url","notify"}
    for key, record in policy["state_records"].items():
        previously = old_fields.get(key,{})
        for field_name, typ in fields[key].items():
            if previously.get(field_name) == typ or field_name in record["expand"]:
                continue
            definite, unresolved = set(), set()
            for named_path in type_paths(typ):
                name = named_path[-1]
                if named_path[0] in external or name not in local_declarations:
                    continue
                candidates = local_declarations[name]
                # Same-file declarations and explicit local module paths can be
                # checked conservatively. A bare imported name from another file
                # or an ambiguous path requires review, not a fictional type proof.
                if len(named_path)==1 and record["file"] in candidates:
                    definite.add(name)
                elif len(named_path)>1:
                    tokens = tuple(part for i,p in enumerate(named_path)
                                   for part in (("::",p) if i else (p,)))
                    matched = [p for p in candidates if matches_record(tokens,{"file":p,"name":name})]
                    if len(matched)==1:
                        definite.add(name)
                    else:
                        unresolved.add(name)
                else:
                    unresolved.add(name)
            where = f"{record['file']}:{record['name']}.{field_name}"
            if definite:
                result.fail("state-wrapper", f"{where} introduces local named record {sorted(definite)}; add explicit expansion (or review the safe independent ownership boundary), do not hide fields")
            if unresolved:
                result.warn("state-wrapper", f"{where} may refer to imported/ambiguous local record {sorted(unresolved)}; review ownership and add expansion if owned")
    result.info("state", "named-record guard is lexical and explicit, not a Rust semantic AST; cfg alternatives counted, opaque/indirect state still reviewed")



FOLDER_WARN = 40
FOLDER_MAX = 60
SHAPE_KEY = re.compile(r"(?:\.|[^\s]+)/(?:\*|[A-Za-z0-9_]+_\*)\Z")


def validate_folder_shape(shape) -> None:
    if not isinstance(shape, dict):
        raise ValueError("folder_shape must be an object")
    warn, hard = shape["warn"], shape["max"]
    if type(warn) is not int or type(hard) is not int or not 0 < warn <= hard:
        raise ValueError("invalid folder_shape thresholds")
    legacy = shape["legacy"]
    if not isinstance(legacy, dict):
        raise ValueError("folder_shape legacy must be an object")
    for key, ceiling in legacy.items():
        if not SHAPE_KEY.fullmatch(key) or not first_party(key):
            raise ValueError(f"invalid folder_shape exception key {key!r}")
        if type(ceiling) is not int or ceiling < 1:
            raise ValueError(f"invalid folder_shape exception ceiling for {key}")
        if key.endswith("_*"):
            if ceiling < 2:
                raise ValueError(f"prefix-family exception must be at least 2: {key}")
        elif ceiling <= hard:
            raise ValueError(f"folder breadth exception must exceed {hard}: {key}")


def shape_source(relative: str) -> bool:
    """Production Rust sources counted for folder shape (dedicated test files excluded)."""
    return relative.startswith("crates/") and production_rust(relative)


def folder_shape_measure(files, warn: int = FOLDER_WARN, hard: int = FOLDER_MAX) -> dict[str, tuple[int, bool, str]]:
    """Return {key: (count, violates_hard_rule, sample path)} for prefix families and wide folders.

    Prefix family: files named `x_*.rs` in one folder form `.../x_*` when there are 3+, or 2+
    when the anchor `x.rs` or the folder `x/` exists beside them. Folder breadth counts the
    production `.rs` files directly inside one folder; more than `warn` is reported.
    """
    files = sorted(files)
    dirs: set[str] = set()
    for f in files:
        parent = PurePosixPath(f).parent
        for q in (parent, *parent.parents):
            dirs.add(q.as_posix())
    by_folder: dict[str, list[str]] = defaultdict(list)
    for f in files:
        if shape_source(f):
            by_folder[PurePosixPath(f).parent.as_posix()].append(f)
    found: dict[str, tuple[int, bool, str]] = {}
    for folder, paths in by_folder.items():
        if len(paths) > warn:
            found[folder + "/"] = (len(paths), len(paths) > hard, paths[0])
        stems = {PurePosixPath(p).name[:-3]: p for p in paths}
        members: dict[str, list[str]] = defaultdict(list)
        for stem, p in stems.items():
            at = stem.find("_")
            if 0 < at < len(stem) - 1:
                members[stem[:at]].append(p)
        for prefix, group in members.items():
            base = prefix if folder == "." else f"{folder}/{prefix}"
            anchored = prefix in stems or base in dirs
            if len(group) >= (2 if anchored else 3):
                found[base + "_*"] = (len(group), True, sorted(group)[0])
    return found


def check_folder_shape(root, paths, policy, old, base, result):
    before = len(result.failures)
    shape = policy.get("folder_shape")
    if shape is None:
        if old.get("folder_shape") is not None:
            result.fail("folder-shape", "folder_shape policy was removed")
        else:
            result.info("folder-shape", "no folder_shape policy")
        return
    legacy = shape["legacy"]
    current = folder_shape_measure(paths, shape["warn"], shape["max"])
    for key in sorted(legacy):
        entry = current.get(key)
        if entry is None or (key.endswith("/") and not entry[1]):
            result.fail("folder-shape", f"stale exception {key}; the violation is gone, remove it")
    for key, (count, hard, sample) in sorted(current.items(), key=lambda kv: (-kv[1][0], kv[0])):
        ceiling = legacy.get(key)
        if key.endswith("_*"):
            kind = "prefix family"
            hint = f"move into {key[:-2]}/"
        else:
            kind = "folder breadth"
            hint = "group into capability subfolders"
        if not hard:
            result.warn("folder-shape", f"{key}: {count} production files ({kind}, soft limit {shape['warn']}; {hint})")
        elif ceiling is None:
            result.fail("folder-shape", f"{key}: {count} files ({kind}; {hint}; e.g. {sample}); "
                        "new violations are not allowed, do not add an exception")
        elif count > ceiling:
            result.fail("folder-shape", f"{key}: {count} files > exception ceiling {ceiling} ({kind}; {hint})")
        else:
            result.warn("folder-shape", f"{key}: {count} files ({kind}; legacy exception, ceiling {ceiling})")
            if count < ceiling:
                result.warn("folder-shape", f"{key}: shrank to {count}; tighten recorded exception ceiling {ceiling}")
    # Ratchet against the trusted baseline policy.
    previous = old.get("folder_shape")
    if previous is None:
        base_files = gitless_stdout(git(root, "ls-tree", "-r", "--name-only", base)).splitlines()
        measured = folder_shape_measure(base_files, shape["warn"], shape["max"])
        for key, ceiling in legacy.items():
            entry = measured.get(key)
            if entry is None or (key.endswith("/") and not entry[1]):
                result.fail("baseline", f"{key}: initial folder_shape exception was not a violation in {base}")
            elif ceiling > entry[0]:
                result.fail("baseline", f"{key}: initial folder_shape exception {ceiling} > baseline {entry[0]}")
        for kind in ("warn", "max"):
            limit = FOLDER_WARN if kind == "warn" else FOLDER_MAX
            if shape[kind] > limit:
                result.fail("baseline", f"folder_shape {kind} {shape[kind]} exceeds the agreed limit {limit}")
    else:
        for kind in ("warn", "max"):
            if shape[kind] > previous[kind]:
                result.fail("baseline", f"folder_shape {kind} increased {previous[kind]} -> {shape[kind]}")
        for key, ceiling in legacy.items():
            if key not in previous["legacy"] or ceiling > previous["legacy"][key]:
                result.fail("baseline", f"{key}: new or increased folder_shape exception {ceiling} "
                            f"(previous {previous['legacy'].get(key)})")
    families = sum(1 for k in current if k.endswith("_*"))
    wide = len(current) - families
    summary = result.ok if len(result.failures) == before else result.info
    summary("folder-shape", f"{families} prefix families; {wide} folders over {shape['warn']} files; "
            f"{len(legacy)} legacy exceptions")


def _cfg_test_spans(tokens):
    """Token index ranges covered by items annotated `#[cfg(test)]` (or cfg(..., test))."""
    spans = []
    i = 0
    n = len(tokens)
    while i < n:
        if tokens[i] == "#" and i + 1 < n and tokens[i + 1] == "[":
            j = matching(tokens, i + 1)
            attr = tokens[i + 2:j]
            if attr and attr[0] == "cfg" and "test" in attr and "not" not in attr:
                k = j + 1
                # Skip further attributes/visibility on the annotated item.
                while k < n and tokens[k] == "#" and k + 1 < n and tokens[k + 1] == "[":
                    k = matching(tokens, k + 1) + 1
                depth = 0
                while k < n:
                    t = tokens[k]
                    if t in "([{":
                        depth += 1
                    elif t in ")]}":
                        depth -= 1
                        # The item's own closing brace ends it (a trailing semicolon may follow).
                        if depth == 0 and t == "}":
                            if k + 1 < n and tokens[k + 1] == ";":
                                k += 1
                            break
                    elif depth == 0 and t == ";":
                        break
                    k += 1
                spans.append((i, k))
                i = k + 1
                continue
            i = j + 1
            continue
        i += 1
    return spans


def check_stderr_safety(root, paths, result):
    before = len(result.failures)
    checked = 0
    for relative in sorted(paths):
        if not (relative.startswith(GUARD_APP + "/") and relative.endswith(".rs")):
            continue
        parts = PurePosixPath(relative).parts
        if "src" not in parts or not production_rust(relative):
            continue
        checked += 1
        tokens = field_tokens(path_under(root, relative).read_text(encoding="utf-8"))
        spans = _cfg_test_spans(tokens)
        for i, t in enumerate(tokens[:-1]):
            if t in {"eprintln", "eprint"} and tokens[i + 1] == "!":
                if any(a <= i <= b for a, b in spans):
                    continue
                result.fail("stderr-safety", f"{relative}: raw {t}! in GUI code can panic when Windows "
                            "detaches stderr; use crate::diag_eprintln! instead")
    summary = result.ok if len(result.failures) == before else result.info
    summary("stderr-safety", f"{checked} nomder GUI sources checked for raw eprintln!/eprint! outside #[cfg(test)]")



DIALOG_WIDTH_RE = re.compile(r"\bDialog::(?:new|alert)\b[\s\S]{0,240}?\.width\(\s*([0-9]+(?:\.[0-9]*)?)\s*\)")


def check_dialog_size(root, paths, result):
    """Enforce DialogSize presets (#200): forbid raw >= 380 Dialog::new/alert widths outside ui/overlay/dialog.rs."""
    before = len(result.failures)
    checked = 0
    for relative in sorted(paths):
        if not (relative.startswith(GUARD_APP + "/src/ui/") and relative.endswith(".rs")):
            continue
        if relative == GUARD_APP + "/src/ui/overlay/dialog.rs" or not production_rust(relative):
            continue
        checked += 1
        text = path_under(root, relative).read_text(encoding="utf-8")
        test_idx = text.find("#[cfg(test)]")
        prod = text if test_idx == -1 else text[:test_idx]
        for match in DIALOG_WIDTH_RE.finditer(prod):
            width = float(match.group(1))
            if width < 380.0:
                continue
            line_no = prod.count("\n", 0, match.start()) + 1
            line_start = prod.rfind("\n", 0, match.start()) + 1
            line_end = prod.find("\n", match.end())
            snippet = prod[line_start:(len(prod) if line_end == -1 else line_end)]
            if "dialog-size:" in snippet:
                continue
            result.fail(
                "dialog-size",
                f"{relative}:{line_no}: raw Dialog width {width:g} >= 380; use ui::overlay::dialog(..., DialogSize::...) "
                "or annotate with `// dialog-size: <reason>`",
            )
    summary = result.ok if len(result.failures) == before else result.info
    summary("dialog-size", f"{checked} nomder UI sources checked for DialogSize preset compliance")


SHARED_HTTP_BUILDER = GUARD_APP + "/src/remote_images/trust.rs"
HTTP_CLIENT_BUILD_RE = re.compile(
    r"\b(?:reqwest\s*::\s*)?(?:blocking\s*::\s*)?Client\s*::\s*(?:builder|new)\s*\("
    r"|\bClientBuilder\s*::\s*new\s*\(|\bureq\s*::")


def check_shared_http_client(root, paths, result):
    """Remote image networking (#207): production code builds HTTP clients only in the shared builder."""
    before = len(result.failures)
    checked = 0
    for relative in sorted(paths):
        if not relative.endswith(".rs") or not production_rust(relative):
            continue
        if relative == SHARED_HTTP_BUILDER:
            continue
        checked += 1
        text = path_under(root, relative).read_text(encoding="utf-8")
        if "Client" not in text and "ureq" not in text:
            continue
        tokens = field_tokens(text)
        spans = _cfg_test_spans(tokens)
        joined = " "
        # Token-level scan so whitespace and line breaks do not hide a builder call.
        for i in range(len(tokens)):
            if any(a <= i <= b for a, b in spans):
                continue
            window = "".join(tokens[i:i + 12])
            if tokens[i] not in {"Client", "ClientBuilder", "ureq"}:
                continue
            if i > 0 and tokens[i - 1] == ".":
                continue
            if HTTP_CLIENT_BUILD_RE.match(window):
                if tokens[i] == "ureq":
                    result.fail("shared-http-client", f"{relative}: ureq used outside {SHARED_HTTP_BUILDER}")
                elif "Client::builder(" in window or "Client::new(" in window or "ClientBuilder::new(" in window:
                    result.fail("shared-http-client", f"{relative}: HTTP client built outside the shared "
                                f"remote-image builder {SHARED_HTTP_BUILDER} (#207)")
    summary = result.ok if len(result.failures) == before else result.info
    summary("shared-http-client", f"{checked} production sources build HTTP clients only via {SHARED_HTTP_BUILDER}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--base", default="origin/master", help="trusted, already-fetched integration commit/ref")
    parser.add_argument("--initial-baseline", help="exact historical commit, only when first introducing policy")
    args = parser.parse_args(argv)
    root = args.root.resolve()
    result = Results()
    exit_code = 0
    try:
        if Path(gitless_stdout(git(root,"rev-parse","--show-toplevel")).strip()).resolve() != root:
            raise GateError("--root must be the checkout root")
        policy = load_policy(path_under(root,POLICY).read_bytes())
        paths = work_paths(root)
        old, base = baseline(root,args.base,args.initial_baseline,policy,result)
        cargo, rustc = installed_tools(root)
        packages = check_workspace(root,paths,policy,metadata(root,cargo,rustc),result)
        targets = check_rune_locks(root,result)
        check_sizes(root,paths,policy,result)
        check_state(root,paths,policy,old,base,result)
        check_folder_shape(root,paths,policy,old,base,result)
        check_stderr_safety(root,paths,result)
        check_dialog_size(root,paths,result)
        check_shared_http_client(root,paths,result)
        if not result.failures and GUARD_APP+"/Cargo.toml" in packages:
            rune_verifier(root,rustc,packages[GUARD_APP+"/Cargo.toml"],targets,result)
        elif result.failures:
            result.warn("rune-verifier", "not executed until preceding declared-policy violations are resolved")
        else:
            result.fail("rune-verifier", f"required app member {GUARD_APP}/Cargo.toml absent")
        exit_code = 1 if result.failures else 0
    except (GateError, OSError, ValueError, UnicodeDecodeError) as exc:
        result.fail("execution", str(exc))
        exit_code = 2
    for msg in result.passes:
        print("PASS",msg)
    for msg in result.observations:
        print("INFO",msg)
    for msg in result.warnings:
        print("WARN",msg)
    for msg in result.failures:
        print("FAIL",msg,file=sys.stderr)
    print(f"architecture guardrails: {'PASS' if not exit_code else 'FAIL'} "
          f"({len(result.failures)} violations/errors, {len(result.warnings)} warnings)")
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
