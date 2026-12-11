"""Интеграционный тест: плагин-RPC против реального `ob2h serve`.

Пропускается, если бинарник не собран (cargo build / cargo test создают
target/debug/ob2h.exe). Запуск: python -m unittest discover -s plugin/tests -p "test_integration.py"
"""

import sys
import tempfile
import time
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "plugin" / "ob2h"))

from _rpc import Ob2hRpc  # noqa: E402

CANDIDATES = [
    # debug свежее после cargo build/test; release может быть залочен живым Hermes
    REPO / "target" / "debug" / "ob2h.exe",
    REPO / "target" / "release" / "ob2h.exe",
    REPO / "target" / "debug" / "ob2h",
    REPO / "target" / "release" / "ob2h",
]
BINARY = next((p for p in CANDIDATES if p.is_file()), None)


@unittest.skipUnless(BINARY, "ob2h binary not built (cargo build)")
class TestRealServer(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.rpc = Ob2hRpc(
            [str(BINARY), "serve"],
            env={"OB2H_DATA_DIR": self.tmp.name},
            restart_backoff=0.1,
        )
        self.rpc.start()
        self.addCleanup(self.rpc.stop)

    def test_handshake_and_contract(self):
        tools = self.rpc.tools_list()
        names = [t["name"] for t in tools]
        # контракт v2.1.0: 59 инструментов (56 v1.9.9 + knowledge_reconcile Ф74.5
        # + doc_section Ф81.1 + project_pr_impact Ф81.2)
        self.assertEqual(len(names), 59)
        for required in (
            "memory_feedback",
            "memory_merge",
            "ralph_start",
            "ralph_iteration",
            "ralph_verdict",
            "ralph_context",
            "ralph_report",
            "ast_diff",
            "ast_history",
            "project_call_path",
            "project_scan_status",
            "secrets_status",
            "secrets_set",
            "secrets_get",
            "secrets_delete",
            "secrets_lock",
            "lesson_save",
            "lesson_recall",
            "lesson_list",
            "lesson_delete",
            "slot_list",
            "slot_get",
            "slot_create",
            "slot_append",
            "slot_replace",
            "slot_delete",
            "memory_timeline",
            "session_recap",
            "memory_verify",
            "memory_audit",
            "viewer_open",
            "knowledge_reconcile",
            "doc_section",
            "project_pr_impact",
        ):
            self.assertIn(required, names)

    def test_turn_lands_in_daily_log(self):
        out = self.rpc.tool_call(
            "session_ingest",
            {
                "messages": [
                    {"role": "user", "content": "Привет, память"},
                    {"role": "assistant", "content": "Привет! Записал."},
                ],
                "session_id": "integ-1",
            },
        )
        self.assertIn("ingested pairs=1", out)

        daily = Path(self.tmp.name) / "workspace" / "daily"
        files = list(daily.glob("*.jsonl"))
        self.assertTrue(files, "daily-лог не создан")
        content = files[0].read_text(encoding="utf-8")
        self.assertIn("Привет, память", content)

    def test_memory_roundtrip(self):
        self.rpc.tool_call(
            "memory_save",
            {"content": "интеграционный факт про ob2h", "importance": 0.9},
        )
        ctx = self.rpc.tool_call("memory_context", {"query": "ob2h"})
        # индексация мгновенная (FTS), вектор — локальная модель; даём шанс
        found = False
        for _ in range(20):
            ctx = self.rpc.tool_call("memory_context", {"query": "ob2h"})
            if "интеграционный факт" in ctx:
                found = True
                break
            time.sleep(0.2)
        self.assertTrue(found, f"факт не всплыл в memory_context: {ctx[:200]}")


if __name__ == "__main__":
    unittest.main()
