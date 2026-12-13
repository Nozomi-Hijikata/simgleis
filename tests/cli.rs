#[test]
fn simulator_contract() {
    let status = std::process::Command::new("python3")
        .args(["tests/contract.py", env!("CARGO_BIN_EXE_simgleis")])
        .status()
        .expect("python3 is required for the CLI tests");
    assert!(status.success());
}
