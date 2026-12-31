"""Measure full client work, including CLI launch for PageSprout."""

import sqlite3
import statistics
import subprocess
import tempfile
import time

runs = [[], []]
for i in range(7):
    with tempfile.TemporaryDirectory() as d:
        rows = [(n, f"item{n}") for n in range(3000)]
        script = (
            "BEGIN\n"
            + "".join(f"PUT {n} {v}\n" for n, v in rows)
            + "COMMIT\n"
            + "".join(f"GET {n}\n" for n, v in rows)
        )
        t = time.perf_counter()
        got = subprocess.check_output(
            ["target/release/pagesprout", d + "/a.db"], input=script, text=True
        )
        runs[0].append(time.perf_counter() - t)
        t = time.perf_counter()
        c = sqlite3.connect(d + "/b.db")
        c.execute("CREATE TABLE items (id INTEGER PRIMARY KEY, value TEXT)")
        c.executemany("INSERT INTO items VALUES(?,?)", rows)
        c.commit()
        expected = [
            c.execute("SELECT * FROM items WHERE id=?", (n,)).fetchone()
            for n, v in rows
        ]
        c.close()
        runs[1].append(time.perf_counter() - t)
        import json

        assert [json.loads(line)[0] for line in got.splitlines()[-3000:]] == [
            list(r) for r in expected
        ]
for name, r in zip(["PageSprout CLI", "SQLite in process"], runs):
    print(name, round(statistics.median(r) * 1000, 2), "ms median, 7 runs")
