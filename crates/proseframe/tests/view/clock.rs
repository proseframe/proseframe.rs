use crate::view::view_rig::host_for;

use proseframe::view::clock::ManualClock;
use proseframe::view::test_host::TestHost;

fn texts(host: &TestHost) -> Vec<String> {
    let doc = host.editor.document();
    (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap())
        .collect()
}

fn timed_host() -> (TestHost, ManualClock) {
    let mut host = host_for(&doc!(p!("<a>")));
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    (host, clock)
}

type PauseCase = (u64, &'static [&'static [&'static str]]);

#[test]
fn typing_resumed_after_a_long_pause_is_a_second_undo_step_and_after_a_short_one_the_same() {
    let cases: &[PauseCase] = &[(600, &[&["one", "two"], &[""]]), (100, &[&[""]])];
    for (pause, undos) in cases {
        let (mut host, clock) = timed_host();
        host.type_text("one");
        host.key("enter");
        host.type_text("two");
        clock.advance(*pause);
        host.type_text(" three");
        assert_eq!(texts(&host), ["one", "two three"]);
        for after in *undos {
            host.key("cmd-z");
            assert_eq!(texts(&host), *after, "a {pause} ms pause");
        }
    }
}

#[test]
fn the_engine_is_told_the_time_of_each_event() {
    let (mut host, clock) = timed_host();
    clock.set(12_345);
    host.type_text("a");
    assert_eq!(host.editor.time_ms(), 12_345);
    clock.advance(5);
    host.key("left");
    assert_eq!(
        host.editor.time_ms(),
        12_350,
        "a key that changes nothing still tells it"
    );
}
