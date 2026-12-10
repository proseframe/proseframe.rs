use proptest::test_runner::{Config, FileFailurePersistence, RngSeed};

pub(crate) const SEED: u64 = 0x7072_6f73_6566_7261;

fn from_env<T: std::str::FromStr>(name: &str, otherwise: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(otherwise)
}

pub(crate) fn config(cases: u32) -> Config {
    Config {
        cases: from_env("PROPS_CASES", cases),
        rng_seed: RngSeed::Fixed(from_env("PROPS_SEED", SEED)),
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource(
            "proptest-regressions",
        ))),
        ..Config::default()
    }
}

pub(crate) mod edits;
pub(crate) mod ops;
pub(crate) mod whole;

pub(crate) const DEADLINE: std::time::Duration = std::time::Duration::from_secs(120);

pub(crate) fn caught<T>(body: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)).unwrap_or_else(|panic| {
        let text = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default();
        Err(format!("panic: {text}"))
    })
}

pub(crate) fn within_deadline(
    body: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(caught(body));
    });
    rx.recv_timeout(DEADLINE)
        .unwrap_or_else(|_| Err(format!("no answer within {DEADLINE:?}")))
}
