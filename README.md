# PageSprout

A Rust database with 4 KiB pages, a B+ tree index and write-ahead recovery.

[Try the browser demo](https://jarynweinel.com/projects/pagesprout/demo/) · [Read the case study](https://jarynweinel.com/projects/pagesprout/) · [Regression tests](https://github.com/Jaryn2/PageSprout/actions/workflows/check.yml)

![PageSprout interactive demo](preview.png)

## Try this first

Open the demo with 24 items on one leaf. Insert item 25 to split the leaf. Run SCAN 20 25 and roll back. The new key disappears and the original leaf returns. The browser runs the Rust parser, page encoding and tree via WebAssembly. Only the native CLI writes to disk.

## Run

Use recent stable Rust. Run cargo test --locked, then cargo run --release -- demo.db and enter one command per line.

```sql
BEGIN
PUT 12 brown boots
PUT 18 green coat
COMMIT
SELECT * FROM items WHERE id BETWEEN 12 AND 18;
BEGIN
DELETE FROM items WHERE id = 12;
ROLLBACK
GET 12
EXPLAIN SCAN 10 20
STATS
```

GET, SCAN, DELETE and PUT also work outside explicit transactions. PUT inserts or replaces. Commands are case sensitive. The parser recognizes the displayed SQL subset, SELECT * FROM items WHERE id = 12, and the simpler native commands. Input is whitespace-delimited, values normalize spaces and allow at most 140 JSON-encoded bytes. EXPLAIN shows the fixed access path for GET or SCAN. Closing stdin drops pending changes. Invalid commands exit the process with an error.

## Write path

Command → staged pages → fsynced pending log → published .wal → database pages → log removal

A locked database has a header, internal nodes and sorted linked leaves. Pages occupy 4 KiB. Internal separators route equal keys rightward. On overflow the right subtree splits off and the separator can propagate to a new root. A 16-page LRU bounds clean pages. Dirty pages remain in memory until commit. Recovery replays the same after-images, so applying them twice is safe. Do not separate a database from its log.

Deletion leaves sparse pages in place. There is no compactor, join planner, multiwriter protocol or corruption repair. Use trusted scratch directories and fresh data. Unix directory sync is implemented. Power-loss behavior on other filesystems is unverified.

## Reproduce

Run cargo build --release --locked and python3 bench.py from this directory. Seven trials insert 3,000 rows in one transaction and read 3,000 keys. The script checks every returned row against SQLite. One local run measured a median 117.57 ms for the PageSprout CLI and 21.52 ms for Python's in-process SQLite. The CLI figure includes launching the process, input parsing and JSON output. This compares these two client workflows, not storage engine throughput in isolation.

The tests exercise an interrupted checkpoint, exclusion of a second writer, rollback, eviction, splitting and range scans against a standard ordered map. A useful follow-up would simulate an interruption after each individual page write.

## Browser checks

Install a stable Rust toolchain (1.88 or newer), Node 22 and Python 3. Run rustup target add wasm32-unknown-unknown, then sh build-web.sh to compile the browser version and exercise the Wasm interface.

Serve the generated demo directory on localhost with Python. Chrome and Node 22 are required for the browser test. With the server running, use a second terminal in the repository root.

```sh
python3 -m http.server 8118 --bind 127.0.0.1 --directory demo
```

```sh
npm install --ignore-scripts --no-save --no-package-lock playwright-core@1.66.1 axe-core@4.14.1
node browser-test.mjs
```

The browser checks exercise keyboard controls, layout at three viewport widths and automated accessibility rules. The application itself does not require npm. This is a personal learning project built with coding assistance.
