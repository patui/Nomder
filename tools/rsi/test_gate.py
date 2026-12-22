from copy import deepcopy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from gate import CHECKS, CONDITIONS, PROOFS, evaluate, read_json, work_plan

DIGEST = "a" * 64


def sample():
    conditions = dict.fromkeys(CONDITIONS, "test identifier") | {
        "profile": "release", "features": [], "rustflags": "", "cache_mode": "process_cold_os_warm",
    }
    w = {"id": "rich_8mib", "mode": "rich_preview", "fixture_sha256": "1" * 64,
         "metrics": {"first_ms": {"min_gain_pct": 10, "max_outlier_pct": 20},
                     "peak_pss_mib": {"max_regression_pct": 5, "max_outlier_pct": 20},
                     "wheel_ms": {"max_regression_pct": 5, "max_outlier_pct": 20}}}
    plan = {"schema": 1, "baseline_commit": "a" * 40, "pairs": 8,
            "conditions": conditions, "workloads": [w]}
    base = {"commit": "a" * 40, "artifact_sha256": "2" * 64, "conditions": conditions}
    cand = {"commit": "b" * 40, "artifact_sha256": "3" * 64, "conditions": conditions}
    quality = {"commit": cand["commit"], "checks": dict.fromkeys(CHECKS, "pass"),
               "run_ref": "test-only-ci", "targeted_ref": "test-only-targeted"}
    trials = []
    for i in range(1, 9):
        order = ("baseline", "candidate")
        for side in order if i % 2 else reversed(order):
            trials.append({"workload": w["id"], "pair": i, "side": side, "status": "pass",
                           "evidence_ref": f"test-only-{i}-{side}",
                           "artifact_sha256": (base if side == "baseline" else cand)["artifact_sha256"],
                           "fixture_sha256": w["fixture_sha256"], "mode": w["mode"],
                           "proof": dict.fromkeys((*PROOFS, "full_process_memory"), True),
                           "metrics": {"first_ms": [100, 104] if side == "baseline" else [80, 84],
                                        "peak_pss_mib": [200, 200], "wheel_ms": [24, 24]}})
    return deepcopy(plan), deepcopy({"plan_sha256": DIGEST, "baseline": base, "candidate": cand,
                                   "quality": quality, "trials": trials})


class GateTest(unittest.TestCase):
    def test_balanced_clean_gain_passes(self):
        plan, ledger = sample()
        rows = evaluate(plan, DIGEST, ledger)
        self.assertTrue(all(r["passed"] for r in rows))
        self.assertEqual(rows[0]["candidate_upper_to_baseline_lower_pct_by_pair"], [84] * 8)

    def test_nominal_speedup_inside_sampling_bounds_does_not_win(self):
        plan, ledger = sample()
        for trial in ledger["trials"]:
            if trial["side"] == "candidate":
                trial["metrics"]["first_ms"] = [82, 91]
        self.assertFalse(evaluate(plan, DIGEST, ledger)[0]["passed"])

    def test_no_win_when_one_primary_pair_is_bad_even_if_seven_improved(self):
        plan, ledger = sample()
        ledger["trials"][1]["metrics"]["first_ms"] = [150, 152]
        row = evaluate(plan, DIGEST, ledger)[0]
        self.assertEqual(row["pairs_meeting_cutoff"], 7)
        self.assertFalse(row["passed"])

    def test_one_guardrail_outlier_blocks_win(self):
        plan, ledger = sample()
        ledger["trials"][1]["metrics"]["peak_pss_mib"] = [260, 260]
        self.assertFalse(evaluate(plan, DIGEST, ledger)[1]["passed"])

    def test_incomparable_entries_do_not_drop_the_row(self):
        changes = [
            (lambda e: e["trials"].pop(), "missing"),
            (lambda e: e["trials"][1].update(pair=2), "order"),
            (lambda e: e["trials"].reverse(), "order"),
            (lambda e: e["trials"][1].update(status="timeout"), "timed out"),
            (lambda e: e["trials"][1].update(artifact_sha256="f" * 64), "executable"),
            (lambda e: e["trials"][1].update(fixture_sha256="f" * 64), "fixture"),
            (lambda e: e["trials"][1].update(mode="disk_readonly"), "rendering mode"),
            (lambda e: e["trials"][1]["proof"].update(same_behavior=False), "semantics"),
            (lambda e: e["trials"][1]["proof"].update(hardware_gpu=False), "hardware"),
            (lambda e: e["trials"][1]["proof"].update(full_process_memory=False), "semantics"),
            (lambda e: e["trials"][1]["metrics"].update(first_ms=[float("nan"), 1]), "finite"),
            (lambda e: e["candidate"]["conditions"].update(features=["fallback"]), "mismatch"),
            (lambda e: e["candidate"]["conditions"].update(rustflags="-Copt-level=3"), "mismatch"),
            (lambda e: e["quality"].update(commit="c" * 40), "another commit"),
            (lambda e: e["quality"]["checks"].update(disk_large_32mib="skip"), "did not pass"),
        ]
        for change, error in changes:
            with self.subTest(error=error):
                plan, ledger = sample()
                change(ledger)
                with self.assertRaisesRegex(ValueError, error):
                    evaluate(plan, DIGEST, ledger)

    def test_example_defines_one_primary_and_two_safety_metrics(self):
        plan, _ = read_json(Path(__file__).with_name("example-plan.json"))
        self.assertEqual(list(work_plan(plan)), ["rich_8mib", "rich_256kib"])

    def test_cli_uses_pinned_plan_bytes_and_public_exit_contract(self):
        plan, ledger = sample()
        script = str(Path(__file__).with_name("gate.py"))
        with tempfile.TemporaryDirectory() as d:
            pa, le = Path(d) / "plan.json", Path(d) / "ledger.json"
            pa.write_text(json.dumps(plan))
            locked = hashlib.sha256(pa.read_bytes()).hexdigest()
            ledger["plan_sha256"] = locked
            args = (sys.executable, script, str(pa), str(le), "--locked-plan-sha256", locked)
            le.write_text(json.dumps(ledger))
            good = subprocess.run(args, capture_output=True, text=True, check=False)
            self.assertEqual(good.returncode, 0, good.stderr)
            self.assertEqual(json.loads(good.stdout)["result"], "candidate qualifies for review")
            ledger["trials"][1]["metrics"]["peak_pss_mib"] = [260, 260]
            le.write_text(json.dumps(ledger))
            no_win = subprocess.run(args, capture_output=True, text=True, check=False)
            self.assertEqual(no_win.returncode, 1, no_win.stderr)
            plan["pairs"] = 10
            pa.write_text(json.dumps(plan))
            stale = subprocess.run(args, capture_output=True, text=True, check=False)
            self.assertEqual(stale.returncode, 2)
            self.assertIn("differs from digest", stale.stderr)
            le.write_text('{"trials": [], "trials": []}')
            with self.assertRaisesRegex(ValueError, "duplicate JSON"):
                read_json(le)


if __name__ == "__main__":
    unittest.main()
