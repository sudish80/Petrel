//! Filesystem benchmarking on real temp files: sequential/random I/O,
//! throughput, metadata, traversal, concurrency, and error handling.

use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::{temp_dir, timed_samples, BenchmarkResult, SuiteConfig};

fn throughput_unit(bytes: usize, elapsed_ns: f64) -> f64 {
    if elapsed_ns <= 0.0 {
        0.0
    } else {
        bytes as f64 / (elapsed_ns / 1e9) / (1024.0 * 1024.0)
    }
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "filesystem";
    let mut results = Vec::new();
    let dir = temp_dir("fs");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return vec![BenchmarkResult::fail(
            category,
            "temp_dir_create",
            e.to_string(),
        )];
    }

    let small_files = cfg.iterations(200).min(1000);

    // Small-file creation (one new file per iteration).
    let mut created: Vec<PathBuf> = Vec::new();
    let samples = timed_samples(small_files, || {
        let path = dir.join(format!("small-{}.txt", created.len()));
        std::fs::write(&path, b"hello petrel").unwrap();
        created.push(path);
    });
    results.push(BenchmarkResult::pass(
        category,
        "small_file_create",
        "ns/op",
        samples,
    ));

    // Sequential read of a small file.
    let small_path = dir.join("small-read.txt");
    std::fs::write(&small_path, vec![b'x'; 4096]).unwrap();
    let samples = timed_samples(cfg.iterations(2000), || {
        let data = std::fs::read(&small_path).unwrap();
        std::hint::black_box(data);
    });
    results.push(BenchmarkResult::pass(
        category,
        "small_file_read",
        "ns/op",
        samples,
    ));

    // Large sequential write + read throughput (1 MiB, cap-aware).
    let large_size = (1024 * 1024).min(cfg.max_payload_bytes.max(64 * 1024));
    let large_path = dir.join("large.bin");
    let payload = vec![0x5Au8; large_size];
    let start = Instant::now();
    std::fs::write(&large_path, &payload).unwrap();
    let write_ns = start.elapsed().as_nanos() as f64;
    results.push(BenchmarkResult::pass(
        category,
        "large_sequential_write_throughput",
        "MiB/s",
        vec![throughput_unit(large_size, write_ns)],
    ));
    let start = Instant::now();
    let read_back = std::fs::read(&large_path).unwrap();
    let read_ns = start.elapsed().as_nanos() as f64;
    assert_eq!(read_back.len(), large_size);
    results.push(BenchmarkResult::pass(
        category,
        "large_sequential_read_throughput",
        "MiB/s",
        vec![throughput_unit(large_size, read_ns)],
    ));

    // Random access: seek-read single bytes across the large file.
    let mut file = std::fs::File::open(&large_path).unwrap();
    let random_ops = cfg.iterations(2000);
    let mut samples = Vec::with_capacity(random_ops);
    let mut state = 0x1234_5678u64;
    for _ in 0..random_ops {
        // xorshift for a deterministic pseudo-random offset sequence.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let offset = state % large_size as u64;
        let start = Instant::now();
        file.seek(SeekFrom::Start(offset)).unwrap();
        let mut byte = [0u8; 1];
        file.read_exact(&mut byte).unwrap();
        samples.push(start.elapsed().as_nanos() as f64);
    }
    results.push(BenchmarkResult::pass(
        category,
        "random_read_1byte",
        "ns/op",
        samples,
    ));
    drop(file);

    // Random write: overwrite 4 KiB blocks at pseudo-random offsets.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(&large_path)
        .unwrap();
    let block = [0xC3u8; 4096];
    let mut state = 0x9E37_79B9u64;
    let samples = timed_samples(cfg.iterations(500), || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let offset = (state % (large_size as u64 / 4096)) * 4096;
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&block).unwrap();
    });
    results.push(BenchmarkResult::pass(
        category,
        "random_write_4kib",
        "ns/op",
        samples,
    ));
    drop(file);

    // File copy throughput.
    let copy_path = dir.join("large-copy.bin");
    let start = Instant::now();
    std::fs::copy(&large_path, &copy_path).unwrap();
    results.push(BenchmarkResult::pass(
        category,
        "file_copy_throughput",
        "MiB/s",
        vec![throughput_unit(
            large_size,
            start.elapsed().as_nanos() as f64,
        )],
    ));

    // Metadata retrieval.
    let samples = timed_samples(cfg.iterations(5000), || {
        let meta = std::fs::metadata(&large_path).unwrap();
        std::hint::black_box(meta.len());
    });
    results.push(BenchmarkResult::pass(
        category,
        "metadata_stat",
        "ns/op",
        samples,
    ));

    // Recursive directory creation + traversal + deletion.
    let tree_root = dir.join("tree");
    let mut files_created = 0usize;
    let start = Instant::now();
    for d in 0..10 {
        let sub = tree_root.join(format!("d{d}"));
        std::fs::create_dir_all(&sub).unwrap();
        for f in 0..20 {
            std::fs::write(sub.join(format!("f{f}.txt")), b"x").unwrap();
            files_created += 1;
        }
    }
    let create_elapsed = start.elapsed().as_nanos() as f64;
    let mut counted = 0usize;
    let start = Instant::now();
    for entry in walk(&tree_root) {
        if entry.is_file() {
            counted += 1;
        }
    }
    let walk_ns = start.elapsed().as_nanos() as f64;
    results.push(BenchmarkResult::pass(
        category,
        "recursive_create_200_files",
        "ns/op",
        vec![create_elapsed / files_created as f64],
    ));
    results.push(
        BenchmarkResult::pass(
            category,
            "recursive_traversal",
            "ns/op",
            vec![walk_ns / counted.max(1) as f64],
        )
        .with_note(format!("counted {counted} of {files_created} files")),
    );
    let start = Instant::now();
    std::fs::remove_dir_all(&tree_root).unwrap();
    results.push(BenchmarkResult::pass(
        category,
        "recursive_delete_tree",
        "ns",
        vec![start.elapsed().as_nanos() as f64],
    ));

    // Concurrent writes from multiple threads to distinct files.
    let workers = cfg.concurrency();
    let per_worker = cfg.iterations(200).max(20);
    let dir_clone = dir.clone();
    let start = Instant::now();
    let handles: Vec<_> = (0..workers)
        .map(|w| {
            let dir = dir_clone.clone();
            std::thread::spawn(move || {
                for i in 0..per_worker {
                    std::fs::write(dir.join(format!("conc-{w}-{i}.bin")), vec![0x33u8; 1024])
                        .unwrap();
                }
            })
        })
        .collect();
    for h in handles {
        let _ = h.join();
    }
    let conc_ns = start.elapsed().as_nanos() as f64;
    results.push(BenchmarkResult::pass(
        category,
        "concurrent_small_writes",
        "ops/s",
        vec![(workers * per_worker) as f64 / (conc_ns / 1e9)],
    ));

    // Error handling: reading a missing file must be a clean Err.
    let missing = std::fs::read(dir.join("does-not-exist.bin"));
    if missing.is_err() {
        results.push(BenchmarkResult::pass(
            category,
            "missing_file_error_handling",
            "bool",
            vec![1.0],
        ));
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "missing_file_error_handling",
            "reading a missing file unexpectedly succeeded",
        ));
    }

    // Cleanup of everything created above.
    for path in &created {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir_all(&dir);
    results
}

fn walk(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push(p);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_finds_nested_files() {
        let dir = temp_dir("walk-test");
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/f.txt"), b"x").unwrap();
        std::fs::write(dir.join("top.txt"), b"x").unwrap();
        assert_eq!(walk(&dir).len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
