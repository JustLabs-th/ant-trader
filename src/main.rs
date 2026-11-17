use ant_trader::{replay, Candle, Strategy};

fn main() {
    let closes = [100.0, 100.0, 100.0, 110.0, 115.0, 90.0, 88.0];
    let candles: Vec<_> = closes
        .iter()
        .enumerate()
        .map(|(index, &close)| Candle {
            closed_at_ms: (index as u64 + 1) * 900_000,
            open: if index == 0 { close } else { closes[index - 1] },
            close,
        })
        .collect();
    let strategy = Strategy {
        version: "ema-demo-v1".into(),
        fast_period: 2,
        slow_period: 3,
        order_budget: 1_000.0,
        fee_bps: 10,
        slippage_bps: 5,
    };
    let result = replay(&candles, strategy, 10_000.0).expect("valid embedded replay fixture");

    println!("Historical replay | synthetic candles | {}", result.strategy.version);
    for row in result.evaluations {
        println!(
            "{} fast={:.4} slow={:.4} {:?}",
            row.closed_at_ms, row.fast_ema, row.slow_ema, row.decision
        );
    }
    for execution in result.executions {
        println!("{execution:?}");
    }
    println!("Final equity: {:.2}", result.equity);
}
