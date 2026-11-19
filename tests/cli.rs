use std::{fs, process::Command};

use serde_json::Value;

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ant-trader"))
}

#[test]
fn demo_writes_a_reproducible_journal_and_never_overwrites_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested/demo.json");
    let output = command()
        .args(["demo", "--journal"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(&path).unwrap();
    let journal: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(journal["schema_version"], 1);
    assert_eq!(journal["snapshot"]["source"], "synthetic");
    assert_eq!(journal["snapshot"]["candles"].as_array().unwrap().len(), 7);
    assert_eq!(
        journal["replay"]["evaluations"].as_array().unwrap().len(),
        7
    );
    assert_eq!(journal["replay"]["strategy"]["fee_bps"], 10);
    assert_eq!(
        journal["replay"]["evaluations"][3]["decision"]["reason"],
        "signal"
    );
    assert_eq!(journal["replay"]["executions"][0]["status"], "filled");
    assert_eq!(journal["replay"]["executions"][0]["side"], "buy");
    assert!((journal["replay"]["equity"].as_f64().unwrap() - 9815.54668120475).abs() < 1e-8);

    // Reconstruct the engine input from the saved snapshot and configuration.
    let candles: Vec<_> = journal["snapshot"]["candles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| ant_trader::Candle {
            closed_at_ms: row["closed_at_ms"].as_u64().unwrap(),
            open: row["open"].as_f64().unwrap(),
            close: row["close"].as_f64().unwrap(),
        })
        .collect();
    let saved = &journal["replay"]["strategy"];
    let strategy = ant_trader::Strategy {
        version: saved["version"].as_str().unwrap().into(),
        fast_period: saved["fast_period"].as_u64().unwrap() as usize,
        slow_period: saved["slow_period"].as_u64().unwrap() as usize,
        order_budget: saved["order_budget"].as_f64().unwrap(),
        fee_bps: saved["fee_bps"].as_u64().unwrap() as u32,
        slippage_bps: saved["slippage_bps"].as_u64().unwrap() as u32,
    };
    let replay = ant_trader::replay(
        &candles,
        strategy,
        journal["starting_cash"].as_f64().unwrap(),
    )
    .unwrap();
    assert_eq!(serde_json::to_value(replay).unwrap(), journal["replay"]);

    let second = command()
        .args(["demo", "--journal"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("never overwritten"));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn invalid_replay_arguments_fail_before_network_access() {
    for arguments in [
        vec!["--fast", "21", "--slow", "9"],
        vec!["--starting-cash", "NaN"],
        vec!["--fee-bps", "10000"],
        vec!["--limit", "2"],
        vec!["--symbol", "BTC/USDT"],
        vec!["--interval", "2m"],
    ] {
        let output = command()
            .arg("replay")
            .args(arguments)
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !error.contains("request failed"),
            "validation reached the network: {error}"
        );
    }
}

#[test]
fn default_command_preserves_offline_demo() {
    let output = command().output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("synthetic"));
    assert!(stdout.contains("Final equity: 9815.55"));
    assert!(!stdout.contains("Journal:"));
}

#[test]
fn baseline_agent_streams_progress_and_saves_its_journal() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("agent.json");
    let output = command()
        .args([
            "agent",
            "--demo",
            "--decider",
            "baseline",
            "--events",
            "json",
            "--journal",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let events: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events[0]["type"], "started");
    assert_eq!(events[0]["decisions"], 40);
    assert_eq!(events.iter().filter(|e| e["type"] == "step").count(), 40);
    let finished = events.last().unwrap();
    assert_eq!(finished["type"], "finished");
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved, finished["journal"]);
    assert_eq!(saved["run"]["decider"]["kind"], "ema_baseline");
    assert!(!saved["run"]["executions"].as_array().unwrap().is_empty());
}

#[test]
fn llm_agent_without_a_terminal_needs_confirmation_or_credentials() {
    let output = command()
        .args(["agent", "--demo"])
        .env("HOME", tempfile::tempdir().unwrap().path())
        .env_remove("ANTHROPIC_API_KEY")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("credentials") || stderr.contains("--yes"),
        "{stderr}"
    );
}
