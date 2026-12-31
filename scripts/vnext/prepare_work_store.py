#!/usr/bin/env python3
"""Copy a stopped Decodex store from schema 65 to 66 without activating it."""

import argparse
from contextlib import closing
from itertools import zip_longest
import os
from pathlib import Path
import sqlite3
import tempfile


SCHEMA = Path(__file__).resolve().parents[2] / "packages/decodex-database" / "schema.sql"
APPLICATION_ID = 0x44435831
SOURCE_VERSION = 65
CURRENT_VERSION = 66
# Keep the retired objects here only. SQLite keeps the original SQL text in its inventory.
RETIRED_SCHEMA = """
CREATE TABLE "agent_dependencies" (
	work_item_id TEXT NOT NULL REFERENCES "agent_work_items"(id),
	depends_on_id TEXT NOT NULL REFERENCES "agent_work_items"(id),
	PRIMARY KEY (work_item_id, depends_on_id),
	CHECK (work_item_id <> depends_on_id)
) STRICT;

CREATE TRIGGER agent_dependency_acyclic BEFORE INSERT ON agent_dependencies
BEGIN
	SELECT RAISE(ABORT, 'dependency cycle') WHERE EXISTS (
		WITH RECURSIVE ancestors(id) AS (
			SELECT NEW.depends_on_id
			UNION
			SELECT depends_on_id FROM agent_dependencies JOIN ancestors ON work_item_id = ancestors.id
		)
		SELECT 1 FROM ancestors WHERE id = NEW.work_item_id
	);
END;

CREATE TRIGGER agent_dependency_immutable BEFORE UPDATE ON agent_dependencies
BEGIN
	SELECT RAISE(ABORT, 'dependency is immutable');
END;

CREATE INDEX work_saved_reply ON work_commands(CAST(json_extract(command_json,'$.response.id') AS TEXT))
 WHERE json_extract(command_json,'$.operation')='keep_response';
"""


def inventory(db: sqlite3.Connection) -> dict[tuple[str, str, str], str]:
    rows = db.execute(
        "SELECT type,name,tbl_name,sql FROM sqlite_schema "
        "WHERE name NOT LIKE 'sqlite_%' AND sql IS NOT NULL"
    )
    return {(kind, name, table): sql for kind, name, table, sql in rows}


def verify(db: sqlite3.Connection, version: int, expected: dict) -> None:
    if (
        db.execute("PRAGMA application_id").fetchone() != (APPLICATION_ID,)
        or db.execute("PRAGMA user_version").fetchone() != (version,)
        or inventory(db) != expected
    ):
        raise ValueError(f"Expected an exact Decodex schema {version}.")
    if (
        db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]
        or db.execute("PRAGMA foreign_key_check").fetchone() is not None
    ):
        raise ValueError("The database failed its integrity or relationship check.")


def read_only(path: Path) -> sqlite3.Connection:
    return sqlite3.connect(path.resolve(strict=True).as_uri() + "?mode=ro", uri=True)


def same_rows(original: sqlite3.Connection, copy: sqlite3.Connection, schema: dict) -> None:
    # Only names from the embedded reference schema are used. Compare one row at
    # a time and keep all credential bytes and operation payloads out of errors.
    tables = [name for kind, name, _ in schema if kind == "table"]
    for table in tables + ["sqlite_sequence"]:
        query = f'SELECT rowid,* FROM "{table}" ORDER BY rowid'
        if any(a != b for a, b in zip_longest(original.execute(query), copy.execute(query))):
            raise ValueError(f"Verification failed for {table}.")


def prepare(source: Path, destination: Path) -> None:
    with closing(read_only(source)) as original:
        # The inventory, backup and final row comparison use the same snapshot.
        original.execute("BEGIN")
        with closing(sqlite3.connect(":memory:")) as reference:
            reference.executescript(SCHEMA.read_text())
            expected = inventory(reference)
            reference.executescript(RETIRED_SCHEMA)
            prior = inventory(reference)
        verify(original, SOURCE_VERSION, prior)
        if original.execute(
            "SELECT EXISTS(SELECT 1 FROM agent_work_items WHERE dispatch_state != 'idle' "
            "OR active_turn_id IS NOT NULL) OR EXISTS(SELECT 1 FROM turns WHERE status = 'active')"
        ).fetchone()[0]:
            raise ValueError("Finish or reconcile active turns before preparing a copy.")
        # Without the old filter a saved excerpt could enter a subsequent turn.
        if original.execute(
            "SELECT 1 FROM work_commands WHERE json_extract(command_json,'$.operation')='keep_response' LIMIT 1"
        ).fetchone():
            raise ValueError("This copy tool cannot preserve the privacy of saved replies.")
        if original.execute("SELECT 1 FROM agent_dependencies LIMIT 1").fetchone():
            raise ValueError("This copy tool cannot preserve legacy agent dependencies.")
        with tempfile.TemporaryDirectory(dir=destination.parent, prefix=".work-store-") as staging:
            output = Path(staging) / "decodex.sqlite3"
            output.touch(mode=0o600, exist_ok=False)
            with closing(sqlite3.connect(output)) as copy:
                original.backup(copy)
                # Publish one complete file. The service enables WAL when it opens it.
                if copy.execute("PRAGMA journal_mode=DELETE").fetchone() != ("delete",):
                    raise ValueError("The staged store needs a separate journal.")
                copy.execute("PRAGMA foreign_keys=ON")
                copy.execute("DROP TABLE agent_dependencies")
                copy.execute("DROP INDEX work_saved_reply")
                copy.execute(f"PRAGMA user_version={CURRENT_VERSION}")
                copy.commit()
            with closing(read_only(output)) as reopened:
                verify(reopened, CURRENT_VERSION, expected)
                same_rows(original, reopened, expected)
            for suffix in ("", "-wal", "-shm", "-journal"):
                if os.path.lexists(str(destination) + suffix):
                    raise FileExistsError("Use an unused output path without SQLite sidecars.")
            # A hard link publishes only after verification and never replaces a path.
            os.link(output, destination)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="schema 65 database with the service stopped")
    parser.add_argument("destination", type=Path, help="unused private path for the new copy")
    args = parser.parse_args()
    try:
        prepare(args.source, args.destination)
    except (OSError, ValueError, sqlite3.Error) as error:
        parser.exit(1, f"Could not prepare a verified copy. {error}\n")


if __name__ == "__main__":
    main()
