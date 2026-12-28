"""Exercise the offline cutover with synthetic accounts and an independent source file."""

from contextlib import closing
import hashlib
import importlib.util
from pathlib import Path
import sqlite3
import stat
import tempfile
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("work_store", ROOT / "scripts/vnext/prepare_work_store.py")
assert spec is not None and spec.loader is not None
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)


def fixture(db: sqlite3.Connection) -> None:
    db.executescript(tool.SCHEMA.read_text())
    db.executescript(tool.RETIRED_SCHEMA)
    db.execute("PRAGMA user_version=65")
    db.execute("PRAGMA application_id=0x44435831")
    db.execute("PRAGMA foreign_keys=ON")
    for number in (1, 2):
        identity, operation = str(number) * 36, str(number + 2) * 36
        provider, label = f"provider-{number}", f"Test account {number}"
        payload = f"synthetic-{number}".encode()
        db.execute("INSERT INTO account_identities VALUES(?,1)", (identity,))
        db.execute(
            "INSERT INTO account_operations(operation_id,account_id,kind,phase,provider,"
            "provider_account_id,requested_display_label,requested_enabled,created_at_micros,"
            "updated_at_micros,completed_at_micros) VALUES(?,?,'enroll','committed','chatgpt',?,?,1,1,2,2)",
            (operation, identity, provider, label),
        )
        db.execute(
            "INSERT INTO accounts VALUES(?,?,1,'available',1,'chatgpt',?,'exact',1,2,NULL)",
            (identity, label, provider),
        )
        db.execute(
            "INSERT INTO account_credentials VALUES(?,?,?,?,?,'chatgpt',?,?,2)",
            (identity, number, 4 + number, hashlib.sha256(payload).hexdigest(), operation, provider, payload),
        )
        db.execute("INSERT INTO account_routing_order VALUES(?,?,1)", (identity, 2 - number))
    db.execute(
        "UPDATE account_routing_control SET mode='fixed',fixed_account_id=?,revision=3",
        ("2" * 36,),
    )
    db.execute("UPDATE desktop_settings SET auto_activate_quota=0,revision=8")
    for agent in ("chat", "assistant", "project"):
        db.execute(
            "INSERT INTO agent_work_items(id,kind,title,instructions,codex_thread_id,status,"
            "created_at_micros,updated_at_micros) VALUES(?,'goal','Gallery','Review',?,'open',1,1)",
            (agent, f"thread-{agent}"),
        )
        db.execute("INSERT INTO agents VALUES(?,?)", (agent, agent == "assistant"))
    db.execute("INSERT INTO projects VALUES('gallery','Gallery','/gallery',NULL,'project')")
    db.execute("INSERT INTO project_agents VALUES('project','gallery')")
    db.execute("INSERT INTO agent_managed_conversations VALUES('chat','assistant')")
    db.execute(
        "INSERT INTO work_commands VALUES('assignment','assistant',?)",
        ('{"operation":"assign","work":{"id":"visit"}}',),
    )
    db.execute(
        "INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros) "
        "VALUES('request','chat','user','Review the exhibition',1)"
    )
    db.commit()


class WorkStoreTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)
        self.before = self.folder / "source #1.db"
        self.after = self.folder / "prepared.db"
        with closing(sqlite3.connect(self.before)) as db:
            fixture(db)

    def test_removes_only_the_retired_schema_objects(self):
        original = self.before.read_bytes()
        tool.prepare(self.before, self.after)
        self.assertEqual(original, self.before.read_bytes())
        self.assertEqual(stat.S_IMODE(self.after.stat().st_mode), 0o600)
        with closing(tool.read_only(self.after)) as db, closing(tool.read_only(self.before)) as source:
            self.assertEqual(db.execute("PRAGMA user_version").fetchone(), (66,))
            self.assertEqual(source.execute("PRAGMA user_version").fetchone(), (65,))
            removed = {name for _, name, _ in tool.inventory(source).keys() - tool.inventory(db).keys()}
            self.assertEqual(
                removed,
                {"agent_dependencies", "agent_dependency_acyclic", "agent_dependency_immutable", "work_saved_reply"},
            )
            self.assertEqual(db.execute("SELECT COUNT(*) FROM agents").fetchone(), (3,))
            self.assertEqual(db.execute("SELECT COUNT(*) FROM accounts").fetchone(), (2,))
            self.assertEqual(db.execute("SELECT * FROM desktop_settings").fetchone(), (1, 0, 8))
            self.assertEqual(db.execute("SELECT * FROM project_agents").fetchone(), ("project", "gallery"))
            self.assertEqual(
                db.execute("SELECT * FROM agent_managed_conversations").fetchone(), ("chat", "assistant")
            )
            self.assertEqual(db.execute("SELECT id FROM work_commands").fetchall(), [("assignment",)])
            self.assertEqual(
                db.execute("SELECT payload FROM agent_inbox_events").fetchone(), ("Review the exhibition",)
            )
            tool.same_rows(source, db, tool.inventory(db))
            rows = db.execute(
                "SELECT c.credential_version,c.schema_version,p.position "
                "FROM account_credentials c JOIN account_operations a ON c.writer_operation_id=a.operation_id "
                "JOIN account_routing_order p ON p.account_id=c.account_id ORDER BY p.position"
            )
            self.assertEqual(rows.fetchall(), [(6, 2, 0), (5, 1, 1)])
        self.assertEqual(set(self.folder.iterdir()), {self.before, self.after})

    def test_refuses_to_discard_dependency_edges(self):
        with closing(sqlite3.connect(self.before)) as db:
            db.execute("INSERT INTO agent_dependencies VALUES('project','chat')")
            db.commit()
        with self.assertRaisesRegex(ValueError, "agent dependencies"):
            tool.prepare(self.before, self.after)
        self.assertFalse(self.after.exists())

    def test_refuses_to_expose_saved_replies_to_future_turns(self):
        with closing(sqlite3.connect(self.before)) as db:
            db.execute(
                "INSERT INTO work_commands VALUES('saved','assistant',?)",
                ('{"operation":"keep_response","response":{"id":"ref"}}',),
            )
            db.commit()
        with self.assertRaisesRegex(ValueError, "saved replies"):
            tool.prepare(self.before, self.after)
        self.assertFalse(self.after.exists())

    def test_refuses_a_second_cutover(self):
        tool.prepare(self.before, self.after)
        with self.assertRaisesRegex(ValueError, "exact Decodex schema 65"):
            tool.prepare(self.after, self.folder / "second.db")
        self.assertEqual(set(self.folder.iterdir()), {self.before, self.after})

    def test_refuses_work_with_unconfirmed_delivery(self):
        with closing(sqlite3.connect(self.before)) as source:
            source.execute("UPDATE agent_work_items SET dispatch_state='unknown' WHERE id='chat'")
            source.commit()
        with self.assertRaisesRegex(ValueError, "reconcile active turns"):
            tool.prepare(self.before, self.after)
        self.assertFalse(self.after.exists())

    def test_backup_reads_the_latest_committed_wal(self):
        with closing(sqlite3.connect(self.before)) as source:
            source.execute("PRAGMA journal_mode=WAL")
            source.execute("UPDATE accounts SET revision=12")
            source.commit()
            tool.prepare(self.before, self.after)
        with closing(tool.read_only(self.after)) as db:
            self.assertEqual(db.execute("SELECT min(revision) FROM accounts").fetchone(), (12,))

    def test_refuses_an_altered_schema_and_preserves_the_input(self):
        with closing(sqlite3.connect(self.before)) as db:
            db.execute("ALTER TABLE accounts ADD COLUMN extra TEXT")
        original = self.before.read_bytes()
        with self.assertRaisesRegex(ValueError, "exact Decodex"):
            tool.prepare(self.before, self.after)
        self.assertFalse(self.after.exists())
        self.assertEqual(original, self.before.read_bytes())

    def test_failure_never_publishes_or_overwrites_an_output(self):
        with patch.object(tool, "same_rows", side_effect=ValueError("different records")):
            with self.assertRaisesRegex(ValueError, "different records"):
                tool.prepare(self.before, self.after)
        self.assertEqual(list(self.folder.iterdir()), [self.before])
        for suffix in ("", "-wal", "-shm", "-journal"):
            conflict = Path(str(self.after) + suffix)
            conflict.write_text("leave intact")
            with self.assertRaises(FileExistsError):
                tool.prepare(self.before, self.after)
            self.assertEqual(conflict.read_text(), "leave intact")
            conflict.unlink()
        with self.assertRaises(FileExistsError):
            tool.prepare(self.before, self.before)


if __name__ == "__main__":
    unittest.main()
