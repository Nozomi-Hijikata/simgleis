#[test]
fn simulator_contract() {
    let status = std::process::Command::new("bash")
        .args(["tests/contract.sh", env!("CARGO_BIN_EXE_simgleis")])
        .status()
        .expect("bash is required for the CLI tests");
    assert!(status.success());
}
