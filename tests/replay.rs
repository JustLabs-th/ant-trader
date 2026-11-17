use ant_trader::{replay, Candle, Decision, Execution, ReplayError, Side, Strategy};

fn strategy() -> Strategy {
    Strategy {
        version: "test-v1".into(),
        fast_period: 1,
        slow_period: 2,
        order_budget: 100.0,
        fee_bps: 100,
        slippage_bps: 100,
    }
}

fn candles() -> [Candle; 5] {
    let prices = [
        (10.0, 10.0),
        (10.0, 10.0),
        (10.0, 12.0),
        (20.0, 9.0),
        (8.0, 8.0),
    ];
    std::array::from_fn(|index| {
        let (open, close) = prices[index];
        Candle {
            closed_at_ms: (index as u64 + 1) * 1_000,
            open,
            close,
        }
    })
}

#[test]
fn fills_at_next_open_and_accounts_for_costs() {
    let result = replay(&candles(), strategy(), 200.0).unwrap();
    assert_eq!(result.evaluations[2].decision, Decision::Signal(Side::Buy));
    match result.executions.as_slice() {
        [Execution::Filled {
            side: Side::Buy,
            signal_at_ms: 3_000,
            fill_candle_closed_at_ms: 4_000,
            price: buy,
            quantity,
            fee: buy_fee,
        }, Execution::Filled {
            side: Side::Sell,
            signal_at_ms: 4_000,
            fill_candle_closed_at_ms: 5_000,
            price: sell,
            fee: sell_fee,
            ..
        }] => {
            assert!((buy - 20.2).abs() < 1e-9);
            assert!((sell - 7.92).abs() < 1e-9);
            assert!((buy_fee - 1.0).abs() < 1e-9);
            assert!((result.equity - (99.0 + quantity * sell - sell_fee)).abs() < 1e-9);
        }
        other => panic!("unexpected executions: {other:?}"),
    }
    assert_eq!(result.quantity, 0.0);
}

#[test]
fn last_signal_is_pending_and_never_fills_on_its_own_candle() {
    let result = replay(&candles()[..3], strategy(), 200.0).unwrap();
    assert_eq!(result.pending_signal, Some((Side::Buy, 3_000)));
    assert!(result.executions.is_empty());
}

#[test]
fn cash_limit_and_duplicate_candles_are_checked() {
    let result = replay(&candles(), strategy(), 100.0).unwrap();
    assert!(matches!(
        result.executions.as_slice(),
        [Execution::InsufficientCash { .. }]
    ));
    assert_eq!(result.cash, 100.0);
    let mut input = candles();
    input[1] = input[0];
    assert_eq!(
        replay(&input, strategy(), 100.0).unwrap_err(),
        ReplayError::NonIncreasingTime(1)
    );
}
