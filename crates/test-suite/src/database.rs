//! Database benchmarking against real SQLite (via rusqlite's bundled
//! amalgamation): creation, inserts, queries, transactions, locking,
//! rollback, index effect, and concurrent readers.

use rusqlite::{params, Connection};

use crate::{temp_dir, timed_batch, timed_samples, BenchmarkResult, SuiteConfig};

fn open_db(path: &std::path::Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS items (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             value INTEGER NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    Ok(conn)
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "database";
    let mut results = Vec::new();
    let dir = temp_dir("db");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return vec![BenchmarkResult::fail(category, "temp_dir", e.to_string())];
    }
    let db_path = dir.join("bench.db");

    // Creation + connection on a fresh file.
    let start = std::time::Instant::now();
    let mut conn = match open_db(&db_path) {
        Ok(conn) => conn,
        Err(e) => return vec![BenchmarkResult::fail(category, "database_create", e)],
    };
    results.push(BenchmarkResult::pass(
        category,
        "database_create_and_connect",
        "ns",
        vec![start.elapsed().as_nanos() as f64],
    ));

    // Single-row inserts (autocommit per statement).
    let singles = cfg.iterations(1000);
    let samples = timed_samples(singles, || {
        conn.execute(
            "INSERT INTO items (name, value) VALUES (?1, ?2)",
            params!["item", 42],
        )
        .unwrap();
    });
    results.push(BenchmarkResult::pass(
        category,
        "single_insert_autocommit",
        "ns/op",
        samples,
    ));

    // Bulk insertion inside one transaction.
    let bulk = cfg.iterations(5000);
    let bulk_ns = timed_batch(|| {
        let tx = conn.transaction().unwrap();
        for i in 0..bulk {
            tx.execute(
                "INSERT INTO items (name, value) VALUES (?1, ?2)",
                params![format!("bulk-{i}"), i as i64],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    });
    results.push(
        BenchmarkResult::pass(
            category,
            "bulk_insert_transaction",
            "ns/op",
            vec![bulk_ns / bulk as f64],
        )
        .with_note(format!("{bulk} rows in one transaction")),
    );

    // Point query by primary key.
    let samples = timed_samples(cfg.iterations(5000), || {
        let value: i64 = conn
            .query_row("SELECT value FROM items WHERE id = 1", [], |row| row.get(0))
            .unwrap_or(0);
        std::hint::black_box(value);
    });
    results.push(BenchmarkResult::pass(
        category,
        "point_query_by_pk",
        "ns/op",
        samples,
    ));

    // Range query (no index on value yet).
    let range_count = || -> usize {
        conn.query_row(
            "SELECT COUNT(*) FROM items WHERE value BETWEEN 100 AND 200",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0) as usize
    };
    let before_count = range_count();
    let samples = timed_samples(cfg.iterations(1000), || {
        std::hint::black_box(range_count());
    });
    results.push(
        BenchmarkResult::pass(category, "range_query_no_index", "ns/op", samples)
            .with_note(format!("matched {before_count} rows")),
    );

    // Same query with an index on value.
    if let Err(e) = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_items_value ON items(value)",
        [],
    ) {
        results.push(BenchmarkResult::fail(
            category,
            "index_create",
            e.to_string(),
        ));
    } else {
        let samples = timed_samples(cfg.iterations(1000), || {
            std::hint::black_box(range_count());
        });
        results.push(BenchmarkResult::pass(
            category,
            "range_query_with_index",
            "ns/op",
            samples,
        ));
    }

    // Rollback: insert inside a transaction then roll back; the row
    // must not exist afterwards.
    let count_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
        .unwrap_or(0);
    {
        let tx = conn.transaction().unwrap();
        tx.execute(
            "INSERT INTO items (name, value) VALUES ('rolled-back', 0)",
            [],
        )
        .unwrap();
        tx.rollback().unwrap();
    }
    let count_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
        .unwrap_or(0);
    if count_after == count_before {
        results.push(BenchmarkResult::pass(
            category,
            "transaction_rollback",
            "bool",
            vec![1.0],
        ));
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "transaction_rollback",
            format!("row count {count_before} -> {count_after} after rollback"),
        ));
    }

    // Locking: a second connection with a short busy timeout must fail
    // (busy) while the first holds an write transaction, then succeed
    // after it commits.
    let lock_result = (|| -> Result<String, String> {
        conn.busy_timeout(std::time::Duration::from_millis(50))
            .map_err(|e| e.to_string())?;
        let tx = conn.transaction().unwrap();
        tx.execute(
            "INSERT INTO items (name, value) VALUES ('lock-holder', 0)",
            [],
        )
        .map_err(|e| e.to_string())?;

        let other = Connection::open(&db_path).map_err(|e| e.to_string())?;
        other
            .busy_timeout(std::time::Duration::from_millis(50))
            .map_err(|e| e.to_string())?;
        let blocked = other.execute(
            "INSERT INTO items (name, value) VALUES ('lock-contender', 0)",
            [],
        );
        let was_busy = blocked.is_err();
        tx.commit().map_err(|e| e.to_string())?;
        // After commit the contender's write succeeds.
        other
            .execute(
                "INSERT INTO items (name, value) VALUES ('lock-contender', 0)",
                [],
            )
            .map_err(|e| e.to_string())?;
        if was_busy {
            Ok("writer blocked while lock held, succeeded after commit".into())
        } else {
            Err("expected busy error while first writer held the lock".into())
        }
    })();
    match lock_result {
        Ok(note) => results.push(
            BenchmarkResult::pass(category, "database_locking", "bool", vec![1.0]).with_note(note),
        ),
        Err(e) => results.push(BenchmarkResult::fail(category, "database_locking", e)),
    }

    // Concurrent readers: read-only queries from several connections.
    let workers = cfg.concurrency();
    let readers_path = db_path.clone();
    let start = std::time::Instant::now();
    let reads_per_thread = cfg.iterations(500);
    let handles: Vec<_> = (0..workers)
        .map(|_| {
            let path = readers_path.clone();
            std::thread::spawn(move || {
                let conn = Connection::open(&path).unwrap();
                let mut total = 0i64;
                for _ in 0..reads_per_thread {
                    total += conn
                        .query_row("SELECT COUNT(*) FROM items", [], |row| row.get::<_, i64>(0))
                        .unwrap_or(0);
                }
                total
            })
        })
        .collect();
    let mut reader_failures = 0usize;
    for h in handles {
        if h.join().is_err() {
            reader_failures += 1;
        }
    }
    let conc_ns = start.elapsed().as_nanos() as f64;
    if reader_failures == 0 {
        results.push(
            BenchmarkResult::pass(
                category,
                "concurrent_readers",
                "ns/op",
                vec![conc_ns / (workers * cfg.iterations(500)) as f64],
            )
            .with_note(format!("{workers} reader threads")),
        );
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "concurrent_readers",
            format!("{reader_failures} reader threads panicked"),
        ));
    }

    // Database size on disk after all workloads.
    let db_size = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
    results.push(BenchmarkResult::pass(
        category,
        "database_file_size",
        "bytes",
        vec![db_size as f64],
    ));

    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
    results
}
