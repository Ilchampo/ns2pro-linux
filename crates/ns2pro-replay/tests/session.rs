use std::process::Command;

#[test]
fn both_transports_replay_the_complete_session_in_order() {
    let output = Command::new(env!("CARGO_BIN_EXE_ns2pro-replay"))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let session = "  connect -> connecting A=up left=(0,0) battery=unknown
  synthetic/09/idle -> connected A=up left=(0,0) battery=6/9
  synthetic/09/press-A -> connected A=down left=(0,0) battery=6/9
  synthetic/09/move-stick -> connected A=down left=(1024,0) battery=6/9
  synthetic/09/battery-change -> connected A=down left=(1024,0) battery=5/9
  reject malformed packet -> connected A=down left=(1024,0) battery=5/9
  disconnect -> disconnected A=up left=(0,0) battery=unknown
  reconnect -> connecting A=up left=(0,0) battery=unknown
  synthetic/09/idle -> connected A=up left=(0,0) battery=6/9
  synthetic/09/press-A -> connected A=down left=(0,0) battery=6/9
  timeout -> disconnected A=up left=(0,0) battery=unknown
  reconnect -> connecting A=up left=(0,0) battery=unknown
  synthetic/09/idle -> connected A=up left=(0,0) battery=6/9
  disconnect -> disconnected A=up left=(0,0) battery=unknown
";

    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("Simulated USB\n{session}Simulated Bluetooth LE\n{session}")
    );
}
