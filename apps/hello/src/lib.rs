//! WASI 0.3 hello: writes a greeting to `wasi:cli/stdout` and exits.

wasip3::cli::command::export!(Hello);

struct Hello;

impl wasip3::exports::cli::run::Guest for Hello {
    async fn run() -> Result<(), ()> {
        let (mut tx, rx) = wasip3::wit_stream::new();
        let (written, ()) = futures::join!(
            async { wasip3::cli::stdout::write_via_stream(rx).await },
            async {
                let rest = tx.write_all(b"Hello, WASI 0.3!\n".to_vec()).await;
                assert!(rest.is_empty());
                drop(tx);
            }
        );
        written.map_err(|_| ())
    }
}
