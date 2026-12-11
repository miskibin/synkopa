#![cfg(windows)]

#[test]
#[ignore = "requires the staged Windows ONNX Runtime"]
fn packaged_cpu_runtime_initializes() {
    if let Err(error) = wave_rmvpe::ort_env() {
        panic!("ONNX Runtime failed to initialize: {error}");
    }
}
