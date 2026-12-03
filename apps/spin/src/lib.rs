//! WASI 0.3 test app that computes forever without calling the host, to check that the host can
//! still interrupt it (docs/SHELL.md). Prints `spin: start` first.

wasip3::cli::command::export!(Spin);

struct Spin;

impl wasip3::exports::cli::run::Guest for Spin {
    async fn run() -> Result<(), ()> {
        let (mut tx, rx) = wasip3::wit_stream::new();
        let (written, ()) = futures::join!(
            async { wasip3::cli::stdout::write_via_stream(rx).await },
            async {
                // A closed stdout is not worth stopping for: there is nobody to tell.
                let _ = tx.write_all(b"spin: start\n".to_vec()).await;
                drop(tx);
            }
        );
        let _ = written;
        busy_loop()
    }
}

/// Never returns. `black_box` keeps the optimizer from removing the loop.
fn busy_loop() -> ! {
    let mut counter: u64 = 0;
    loop {
        counter = std::hint::black_box(counter.wrapping_add(1));
    }
}
