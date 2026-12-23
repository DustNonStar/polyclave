use std::{
    io,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    time::Duration,
};

/// A loopback listener that the offline Worker fixture connects to when it runs.
/// The accept is async, so a timeout really cancels it. A blocking `accept` in
/// `spawn_blocking` outlives its timeout, and the test runtime then waits for
/// that thread forever when it shuts down.
pub(super) struct WorkerBarrier(tokio::net::TcpListener);

impl WorkerBarrier {
    /// Panics at once when this process cannot connect to its own listener. A
    /// Worker sandbox allows the bind but denies the connect, and the fixture
    /// inherits that sandbox, so it could never reach the barrier.
    pub(super) async fn bind() -> Self {
        check_loopback(|address| {
            TcpStream::connect_timeout(&address, Duration::from_secs(5)).map(drop)
        })
        .unwrap_or_else(|reason| panic!("{reason}"));
        Self::listen().await
    }

    async fn listen() -> Self {
        Self(
            tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .unwrap(),
        )
    }

    pub(super) fn address(&self) -> SocketAddr {
        self.0.local_addr().unwrap()
    }

    /// The Worker's connection as a blocking stream.
    pub(super) async fn accept(
        self,
        limit: Duration,
    ) -> Result<TcpStream, tokio::time::error::Elapsed> {
        let (stream, _) = tokio::time::timeout(limit, self.0.accept()).await?.unwrap();
        let stream = stream.into_std().unwrap();
        stream.set_nonblocking(false).unwrap();
        Ok(stream)
    }
}

fn check_loopback(connect: impl FnOnce(SocketAddr) -> io::Result<()>) -> Result<(), String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| connect(listener.local_addr()?))
        .map_err(|error| {
            format!(
                "host-only test: a Worker cannot reach a loopback port here, \
                 as in a restricted Worker sandbox: {error}"
            )
        })
}

#[test]
fn unreachable_worker_barrier_fails_promptly_instead_of_hanging() {
    let denied = check_loopback(|_| Err(io::ErrorKind::PermissionDenied.into())).unwrap_err();
    assert!(denied.starts_with("host-only test:"), "{denied}");

    // On its own thread, because the hang was in the runtime's shutdown.
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let timed_out = runtime.block_on(async {
            let barrier = WorkerBarrier::listen().await;
            barrier.accept(Duration::from_millis(50)).await.is_err()
        });
        drop(runtime);
        done.send(timed_out).unwrap();
    });
    assert!(
        finished
            .recv_timeout(Duration::from_secs(10))
            .expect("the runtime must shut down after the barrier timed out"),
        "nobody connected to the barrier"
    );
}
