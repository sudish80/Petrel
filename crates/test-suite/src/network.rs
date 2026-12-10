//! Network benchmarking over real loopback TCP: connect latency,
//! request/response throughput (raw and minimal HTTP/1.0), concurrent
//! clients, timeouts, and failure modes. HTTPS/WebSocket report
//! Unsupported — this workspace has no TLS or WebSocket stack.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::{timed_samples, BenchmarkResult, SuiteConfig};

const HTTP_BODY: &[u8] = b"hello from the loopback bench server";

fn spawn_http_server() -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(mut socket) => {
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 1024];
                        let _ = socket.read(&mut buf);
                        let response = format!(
                            "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{}",
                            HTTP_BODY.len(),
                            String::from_utf8_lossy(HTTP_BODY)
                        );
                        let _ = socket.write_all(response.as_bytes());
                    });
                }
                Err(_) => break,
            }
        }
    });
    (port, handle)
}

fn http_get(port: u16) -> Result<usize, String> {
    let mut stream =
        TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("connect: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(b"GET / HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|e| e.to_string())?;
    if response.windows(6).any(|w| w == b"200 OK") {
        Ok(response.len())
    } else {
        Err(format!(
            "unexpected response: {}",
            String::from_utf8_lossy(&response[..response.len().min(80)])
        ))
    }
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "network";
    let mut results = Vec::new();
    let (port, _server) = spawn_http_server();

    // Connect + request/response latency.
    let samples = timed_samples(cfg.iterations(2000), || match http_get(port) {
        Ok(_) => (),
        Err(e) => panic!("loopback http failed: {e}"),
    });
    results.push(BenchmarkResult::pass(
        category,
        "loopback_http_request_latency",
        "ns/op",
        samples,
    ));

    // Throughput with a larger body: serve 1 MiB (cap-aware) by
    // repeating the body pattern per request via a custom handler is
    // overkill; instead measure raw TCP echo throughput here.
    let echo_listener = TcpListener::bind("127.0.0.1:0").expect("bind echo");
    let echo_port = echo_listener.local_addr().unwrap().port();
    let echo_handle = std::thread::spawn(move || {
        if let Ok((mut socket, _)) = echo_listener.accept() {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match socket.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if socket.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
    let payload_size = (1024 * 1024).min(cfg.max_payload_bytes.max(64 * 1024));
    let payload = vec![0x7Eu8; payload_size];
    let echo_result = (|| -> Result<f64, String> {
        let mut stream = TcpStream::connect(("127.0.0.1", echo_port)).map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| e.to_string())?;
        let start = Instant::now();
        stream.write_all(&payload).map_err(|e| e.to_string())?;
        let mut echoed = vec![0u8; payload_size];
        stream.read_exact(&mut echoed).map_err(|e| e.to_string())?;
        if echoed != payload {
            return Err("echo payload mismatch".into());
        }
        Ok(payload_size as f64 / start.elapsed().as_secs_f64() / (1024.0 * 1024.0))
    })();
    let _ = echo_handle;
    match echo_result {
        Ok(mib_s) => results.push(BenchmarkResult::pass(
            category,
            "loopback_tcp_echo_throughput",
            "MiB/s",
            vec![mib_s],
        )),
        Err(e) => results.push(BenchmarkResult::fail(
            category,
            "loopback_tcp_echo_throughput",
            e,
        )),
    }

    // Concurrent HTTP clients.
    let workers = cfg.concurrency();
    let per_worker = cfg.iterations(200).max(20);
    let start = Instant::now();
    let handles: Vec<_> = (0..workers)
        .map(|_| {
            std::thread::spawn(move || {
                let mut failures = 0usize;
                for _ in 0..per_worker {
                    if http_get(port).is_err() {
                        failures += 1;
                    }
                }
                failures
            })
        })
        .collect();
    let mut failures = 0usize;
    for h in handles {
        failures += h.join().unwrap_or(1);
    }
    let total = workers * per_worker;
    if failures == 0 {
        results.push(
            BenchmarkResult::pass(
                category,
                "concurrent_http_throughput",
                "ops/s",
                vec![total as f64 / start.elapsed().as_secs_f64()],
            )
            .with_note(format!("{workers} concurrent clients, {total} requests")),
        );
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "concurrent_http_throughput",
            format!("{failures} of {total} requests failed"),
        ));
    }

    // Connection refused (offline/local failure mode): connect to a
    // port with no listener must fail fast with an error.
    let refused_start = Instant::now();
    let refused = TcpStream::connect(("127.0.0.1", 1));
    let refused_ns = refused_start.elapsed().as_nanos() as f64;
    if refused.is_err() {
        results.push(BenchmarkResult::pass(
            category,
            "connection_refused_latency",
            "ns",
            vec![refused_ns],
        ));
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "connection_refused_latency",
            "connected to port 1 unexpectedly",
        ));
    }

    // Connect timeout: dial a TEST-NET (RFC 5737) address with a short
    // timeout; it must time out rather than hang.
    let timeout_addr = "192.0.2.1:65000";
    let start = Instant::now();
    let timed = ("192.0.2.1", 65000)
        .to_socket_addrs()
        .ok()
        .and_then(|mut it| it.next())
        .map(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(1500)));
    let elapsed = start.elapsed();
    match timed {
        Some(Err(_)) if elapsed < Duration::from_secs(10) => {
            results.push(BenchmarkResult::pass(
                category,
                "connect_timeout",
                "ms",
                vec![elapsed.as_millis() as f64],
            ));
        }
        Some(Ok(_)) => results.push(BenchmarkResult::fail(
            category,
            "connect_timeout",
            "unexpectedly connected to TEST-NET address",
        )),
        Some(Err(e)) => results.push(BenchmarkResult::fail(
            category,
            "connect_timeout",
            format!("{e} after {:?}", elapsed),
        )),
        None => results.push(BenchmarkResult::skipped(
            category,
            "connect_timeout",
            format!("could not resolve {timeout_addr}"),
        )),
    }

    // DNS failure: .invalid must not resolve.
    let dns_start = Instant::now();
    let dns = "nonexistent.petrel-bench.invalid:80".to_socket_addrs();
    let dns_ns = dns_start.elapsed().as_nanos() as f64;
    match dns {
        Ok(mut iter) => {
            if iter.next().is_some() {
                results.push(BenchmarkResult::fail(
                    category,
                    "dns_failure_handling",
                    "resolved a .invalid hostname unexpectedly",
                ));
            } else {
                results.push(BenchmarkResult::pass(
                    category,
                    "dns_failure_handling",
                    "ns",
                    vec![dns_ns],
                ));
            }
        }
        Err(_) => results.push(BenchmarkResult::pass(
            category,
            "dns_failure_handling",
            "ns",
            vec![dns_ns],
        )),
    }

    results.push(BenchmarkResult::unsupported(
        category,
        "https_requests",
        "no TLS stack in the workspace (no rustls/native-tls dependency); HTTPS is not measurable honestly here",
    ));
    results.push(BenchmarkResult::unsupported(
        category,
        "websocket_connections",
        "no WebSocket implementation in the workspace",
    ));
    results.push(BenchmarkResult::unsupported(
        category,
        "reconnection_behavior",
        "no client reconnect logic exists in petrel-networking to measure (raw TCP primitives only)",
    ));
    results
}

use std::net::ToSocketAddrs as _;
