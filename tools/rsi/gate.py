#!/usr/bin/env python3
"""Evaluate a predeclared, same-app Nomder A/B experiment; never run trials or publish."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
from statistics import median
import sys

CHECKS = ("workspace_locked", "ui_replay", "untitled_close", "disk_large_32mib", "targeted")
PROOFS = ("complete_output", "same_behavior", "input_unchanged", "hardware_gpu")
CONDITIONS = ("host", "target", "rustc", "profile", "features", "rustflags", "build_recipe",
              "backend", "display", "fonts", "cache_mode", "harness")
DIGEST = re.compile(r"[a-f0-9]{64}")
COMMIT = re.compile(r"[a-f0-9]{40}")
ID = re.compile(r"[a-z][a-z0-9_]{0,39}")
MO_LIMIT = 1024 * 1024


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fields(value, keys, where):
    require(type(value) is dict and set(value) == set(keys), f"{where}: wrong/missing fields")


def match(value, pattern, where):
    require(type(value) is str and pattern.fullmatch(value), f"{where}: invalid format")


def label(value, where, *, empty=False):
    require(type(value) is str and len(value) <= 512 and value.isprintable()
            and (empty or bool(value.strip())), f"{where}: expected a short text identifier")


def number(value, where, *, low, high):
    require(type(value) in (int, float) and low <= value <= high,
            f"{where}: expected a finite number in [{low}, {high}]")


def exact_conditions(value):
    fields(value, CONDITIONS, "conditions")
    for key in CONDITIONS:
        if key != "features":
            # Empty rustflags are normal. str.isprintable() returns True for "".
            label(value[key], key, empty=key == "rustflags")
    features = value["features"]
    require(type(features) is list and len(features) <= 32, "features: invalid list")
    for feature in features:
        label(feature, "feature")
    require(sorted(set(features)) == features, "features: use a sorted unique list")
    require(value["profile"] == "release", "hardware timings must use Release")
    require(value["cache_mode"] == "process_cold_os_warm", "invalid cache protocol")


def work_plan(plan):
    fields(plan, ("schema", "baseline_commit", "pairs", "conditions", "workloads"), "plan")
    require(type(plan["schema"]) is int and plan["schema"] == 1, "unsupported plan schema")
    match(plan["baseline_commit"], COMMIT, "baseline commit")
    pairs = plan["pairs"]
    require(type(pairs) is int and 6 <= pairs <= 12 and pairs % 2 == 0,
            "use 6, 8, 10 or 12 predetermined balanced pairs")
    exact_conditions(plan["conditions"])
    require(type(plan["workloads"]) is list and 1 <= len(plan["workloads"]) <= 8, "workloads")
    work = {}
    primaries = guards = 0
    for w in plan["workloads"]:
        fields(w, ("id", "fixture_sha256", "mode", "metrics"), "workload")
        key = w["id"]
        match(key, ID, "workload id")
        require(key not in work, f"{key}: duplicate workload")
        match(w["fixture_sha256"], DIGEST, f"{key} fixture digest")
        require(w["mode"] in ("rich_preview", "disk_readonly", "editor"), f"{key}: invalid mode")
        ms = w["metrics"]
        require(type(ms) is dict and 2 <= len(ms) <= 8, f"{key}: need at least 2 metrics")
        for metric, bounds in ms.items():
            match(metric, ID, "metric id")
            if type(bounds) is dict and "min_gain_pct" in bounds:
                fields(bounds, ("min_gain_pct", "max_outlier_pct"), metric)
                number(bounds["min_gain_pct"], metric, low=1, high=80)
                number(bounds["max_outlier_pct"], metric, low=0, high=80)
                primaries += 1
            else:
                fields(bounds, ("max_regression_pct", "max_outlier_pct"), metric)
                number(bounds["max_regression_pct"], metric, low=0, high=30)
                number(bounds["max_outlier_pct"], metric, low=bounds["max_regression_pct"], high=80)
                guards += 1
        work[key] = w
    require(primaries == 1 and guards >= 2, "predeclare exactly one primary metric and at least two guardrails")
    return work


def evaluate(plan, expected_plan, record):
    work = work_plan(plan)
    fields(record, ("plan_sha256", "baseline", "candidate", "quality", "trials"), "ledger")
    require(record["plan_sha256"] == expected_plan, "ledger does not name the locked plan")
    for side in ("baseline", "candidate"):
        b = record[side]
        fields(b, ("commit", "artifact_sha256", "conditions"), side)
        match(b["commit"], COMMIT, f"{side} commit")
        match(b["artifact_sha256"], DIGEST, f"{side} executable digest")
        exact_conditions(b["conditions"])
        require(b["conditions"] == plan["conditions"], f"{side} build or environment mismatch")
    base, candidate = record["baseline"], record["candidate"]
    require(base["commit"] == plan["baseline_commit"], "wrong baseline commit")
    require(candidate["commit"] != base["commit"] and candidate["artifact_sha256"] != base["artifact_sha256"],
            "expect different baseline and candidate executables")
    quality = record["quality"]
    fields(quality, ("commit", "run_ref", "targeted_ref", "checks"), "quality")
    require(quality["commit"] == candidate["commit"], "CI refers to another commit")
    for ref in ("run_ref", "targeted_ref"):
        label(quality[ref], ref)
    fields(quality["checks"], CHECKS, "quality checks")
    require(all(quality["checks"][key] == "pass" for key in CHECKS), "P0 or targeted check did not pass")
    pairs = plan["pairs"]
    trials = record["trials"]
    require(type(trials) is list and len(trials) == 2 * pairs * len(work), "missing/extra trials")
    entries = {key: [] for key in work}
    for trial in trials:
        fields(trial, ("workload", "pair", "side", "status", "artifact_sha256",
                       "fixture_sha256", "mode", "proof", "metrics", "evidence_ref"), "trial")
        key = trial["workload"]
        require(type(key) is str and key in work, "unexpected workload")
        cfg = work[key]
        index = len(entries[key])
        pair = index // 2 + 1
        want_side = ("baseline", "candidate")[(index % 2) ^ ((pair - 1) % 2)]
        require(type(trial["pair"]) is int and trial["pair"] == pair and trial["side"] == want_side,
                f"{key}: unbalanced order, missing or duplicate trial at pair {pair}")
        label(trial["evidence_ref"], "trial evidence")
        require(trial["status"] == "pass", f"{key}, pair {pair}: failed, skipped or timed out")
        require(trial["artifact_sha256"] == record[want_side]["artifact_sha256"],
                f"{key}, pair {pair}: executable mismatch")
        require(trial["fixture_sha256"] == cfg["fixture_sha256"], f"{key}, pair {pair}: wrong fixture")
        require(trial["mode"] == cfg["mode"], f"{key}, pair {pair}: changed rendering mode")
        proof = (*PROOFS, "full_process_memory") if "peak_pss_mib" in cfg["metrics"] else PROOFS
        fields(trial["proof"], proof, "rendering proof")
        require(all(trial["proof"][k] is True for k in proof), f"{key}, pair {pair}: semantics or hardware not verified")
        fields(trial["metrics"], cfg["metrics"], "trial metrics")
        for m, value in trial["metrics"].items():
            require(type(value) is list and len(value) == 2, f"{m}: expect [lower, upper]")
            for x in value:
                number(x, m, low=0.000001, high=1_000_000_000)
            require(value[0] <= value[1], f"{m}: inverted bounds")
        entries[key].append(trial["metrics"])
    report = []
    for key, rows in entries.items():
        require(len(rows) == 2 * pairs, f"{key}: wrong number of trials")
        for m, limit in work[key]["metrics"].items():
            a, b = [], []
            for i in range(pairs):
                first, second = rows[2*i:2*i+2]
                old, new = (first, second) if i % 2 == 0 else (second, first)
                a.append(old[m])
                b.append(new[m])
            # Worst plausible observation for the candidate/body, not a statistical CI.
            ratios = [new[1] / old[0] for old, new in zip(a, b)]
            primary = "min_gain_pct" in limit
            cutoff = 1 - limit["min_gain_pct"]/100 if primary else 1 + limit["max_regression_pct"]/100
            above_threshold = sum(x <= cutoff for x in ratios)
            if primary:
                passed = (above_threshold >= math.ceil(0.75 * pairs)
                          and max(ratios) <= 1 + limit["max_outlier_pct"]/100)
            else:
                passed = median(ratios) <= cutoff and max(ratios) <= 1 + limit["max_outlier_pct"]/100
            report.append({"workload": key, "metric": m, "passed": passed, "primary": primary,
                           "base_median_bounds": [median(v[i] for v in a) for i in range(2)],
                           "candidate_median_bounds": [median(v[i] for v in b) for i in range(2)],
                           "candidate_upper_to_baseline_lower_pct_by_pair": [round(100*x, 3) for x in ratios],
                           "pairs_meeting_cutoff": above_threshold})
    return report


def read_json(path):
    def unique(items):
        result = {}
        for key, value in items:
            require(key not in result, f"duplicate JSON field {key!r}")
            result[key] = value
        return result

    with path.open("rb") as f:
        data = f.read(MO_LIMIT + 1)
    require(len(data) <= MO_LIMIT, "input exceeds 1 MiB")
    return json.loads(data.decode("utf-8"), object_pairs_hook=unique), hashlib.sha256(data).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plan", type=Path)
    parser.add_argument("ledger", type=Path)
    parser.add_argument("--locked-plan-sha256", required=True, help="plan digest recorded before testing")
    args = parser.parse_args()
    try:
        plan, digest = read_json(args.plan)
        require(digest == args.locked_plan_sha256, "plan differs from digest recorded before testing")
        work_plan(plan)
        require(not any(str(v).startswith("REPLACE:") for v in plan["conditions"].values()),
                "fill in the actual experiment metadata, not the example placeholders")
        ledger, ledger_digest = read_json(args.ledger)
        results = evaluate(plan, digest, ledger)
    except (ValueError, OSError, RecursionError) as err:
        print(f"NOT COMPARABLE: {err}", file=sys.stderr)
        return 2
    passed = all(row["passed"] for row in results)
    print(json.dumps({"result": "candidate qualifies for review" if passed else "no verified win",
                      "plan_sha256": digest, "ledger_sha256": ledger_digest,
                      "baseline_commit": ledger["baseline"]["commit"],
                      "candidate_commit": ledger["candidate"]["commit"], "results": results},
                     indent=2, allow_nan=False))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
