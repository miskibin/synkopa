//! The executor is process-wide, so this has a test binary of its own.

#[test]
fn work_asked_for_on_the_executors_own_thread_runs_inline() {
    // a queue nobody drains while the caller waits, as in a plugin host process: a job
    // posted to the calling thread would never run
    assert!(wave_clap::set_main_thread_executor(|_job| {}));
    assert_eq!(wave_clap::on_main_thread(|| 7), 7);
}
