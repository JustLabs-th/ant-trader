//! Public Binance TH REST market data. No credentials or order endpoints.

use std::{io::Read, time::Duration};

use anyhow::{bail, ensure, Context, Result};
use reqwest::blocking::Client;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

use crate::Candle;

const BASE_URL: &str = "https://api.binance.th";
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
pub const INTERVALS: [&str; 15] = [
    "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "6h", "8h", "12h", "1d", "3d", "1w", "1M",
];

#[derive(Clone, Debug, Serialize)]
pub struct MarketCandle {
    pub opened_at_ms: u64,
    pub closed_at_ms: u64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Debug, Serialize)]
pub struct MarketSnapshot {
    pub source: String,
    pub symbol: String,
    pub interval: String,
    /// Binance TH server time captured before fetching the candles.
    pub as_of_ms: u64,
    pub candles: Vec<MarketCandle>,
}

impl MarketSnapshot {
    pub fn replay_candles(&self) -> Vec<Candle> {
        self.candles
            .iter()
            .map(|candle| Candle {
                closed_at_ms: candle.closed_at_ms,
                open: candle.open,
                close: candle.close,
            })
            .collect()
    }
}

pub struct BinanceThClient {
    client: Client,
    base_url: String,
}

impl BinanceThClient {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("ant-trader/", env!("CARGO_PKG_VERSION")))
                .build()
                .context("could not create market data client")?,
            base_url: BASE_URL.into(),
        })
    }

    /// Fetch up to `limit` bars, then exclude any bar not closed at server time.
    /// A single request is made for each endpoint; HTTP errors are not retried.
    pub fn fetch_closed_candles(
        &self,
        symbol: &str,
        interval: &str,
        limit: u16,
    ) -> Result<MarketSnapshot> {
        ensure!(
            !symbol.is_empty()
                && symbol.len() <= 32
                && symbol
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()),
            "symbol must contain 1–32 uppercase ASCII letters or digits"
        );
        ensure!(
            INTERVALS.contains(&interval),
            "unsupported candle interval: {interval}"
        );
        ensure!(
            (1..=1000).contains(&limit),
            "limit must be between 1 and 1000"
        );

        #[derive(Deserialize)]
        struct ServerTime {
            #[serde(rename = "serverTime")]
            server_time: u64,
        }

        let time: ServerTime = self.get_json("/api/v1/time", &[])?;
        ensure!(time.server_time > 0, "invalid Binance TH server time");
        let rows: Vec<Vec<Value>> = self.get_json(
            "/api/v1/klines",
            &[
                ("symbol", symbol.to_owned()),
                ("interval", interval.to_owned()),
                ("limit", limit.to_string()),
                ("endTime", (time.server_time - 1).to_string()),
            ],
        )?;
        ensure!(
            rows.len() <= usize::from(limit),
            "Binance TH returned more bars than requested"
        );
        let candles = parse_closed_candles(rows, time.server_time)?;
        ensure!(
            !candles.is_empty(),
            "Binance TH returned no closed candles for {symbol} {interval}"
        );
        Ok(MarketSnapshot {
            source: "binance_th".into(),
            symbol: symbol.into(),
            interval: interval.into(),
            as_of_ms: time.server_time,
            candles,
        })
    }

    fn get_json<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        let response = self
            .client
            .get(format!("{}{path}", self.base_url))
            .query(query)
            .send()
            .with_context(|| format!("Binance TH request failed: {path}"))?;
        let status = response.status();
        if !status.is_success() {
            bail!("Binance TH {path} returned HTTP {status}; no retry was attempted");
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("could not read Binance TH response: {path}"))?;
        ensure!(
            bytes.len() as u64 <= MAX_RESPONSE_BYTES,
            "Binance TH response exceeded 2 MiB"
        );
        serde_json::from_slice(&bytes).with_context(|| format!("invalid Binance TH JSON: {path}"))
    }
}

fn parse_closed_candles(rows: Vec<Vec<Value>>, as_of_ms: u64) -> Result<Vec<MarketCandle>> {
    let mut candles: Vec<MarketCandle> = Vec::with_capacity(rows.len());
    let mut previous_close: Option<u64> = None;
    for (index, row) in rows.into_iter().enumerate() {
        ensure!(row.len() >= 7, "kline {index} has fewer than 7 fields");
        let timestamp = |position: usize| -> Result<u64> {
            row[position]
                .as_u64()
                .with_context(|| format!("invalid timestamp in kline {index}, field {position}"))
        };
        let number = |position: usize| -> Result<f64> {
            let number: f64 = row[position]
                .as_str()
                .with_context(|| {
                    format!("expected decimal string in kline {index}, field {position}")
                })?
                .parse()
                .with_context(|| format!("invalid number in kline {index}, field {position}"))?;
            ensure!(
                number.is_finite(),
                "non-finite value in kline {index}, field {position}"
            );
            Ok(number)
        };
        let candle = MarketCandle {
            opened_at_ms: timestamp(0)?,
            closed_at_ms: timestamp(6)?,
            open: number(1)?,
            high: number(2)?,
            low: number(3)?,
            close: number(4)?,
            volume: number(5)?,
        };
        ensure!(
            candle.opened_at_ms < candle.closed_at_ms,
            "invalid time range in kline {index}"
        );
        if let Some(previous) = previous_close {
            ensure!(
                previous.checked_add(1) == Some(candle.opened_at_ms),
                "duplicate, unordered, or missing candle at kline {index}"
            );
        }
        previous_close = Some(candle.closed_at_ms);
        ensure!(
            candle.low > 0.0
                && candle.low <= candle.open
                && candle.low <= candle.close
                && candle.high >= candle.open
                && candle.high >= candle.close
                && candle.volume >= 0.0,
            "invalid OHLCV values in kline {index}"
        );
        // Close timestamps are inclusive. A candle closing exactly at as_of_ms
        // may still be in progress and must not influence a replay.
        if candle.closed_at_ms < as_of_ms {
            candles.push(candle);
        }
    }
    Ok(candles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{io::Write, net::TcpListener, thread};

    fn rows() -> Vec<Vec<Value>> {
        serde_json::from_value(json!([
            [0, "10", "12", "9", "11", "2", 59_999],
            [60_000, "11", "13", "10", "12", "3", 119_999],
            [120_000, "12", "14", "11", "13", "4", 179_999]
        ]))
        .unwrap()
    }

    #[test]
    fn excludes_unclosed_candles_using_inclusive_close_time() {
        let candles = parse_closed_candles(rows(), 119_999).unwrap();
        assert_eq!(candles.len(), 1);
        assert_eq!(candles[0].close, 11.0);
        assert_eq!(parse_closed_candles(rows(), 120_000).unwrap().len(), 2);
    }

    #[test]
    fn rejects_invalid_prices_timestamps_and_gaps() {
        for (column, value) in [
            (1, json!("NaN")),
            (2, json!("8")),
            (3, json!("0")),
            (5, json!("-1")),
            (6, json!(-1)),
        ] {
            let mut input = rows();
            input[0][column] = value;
            assert!(parse_closed_candles(input, 200_000).is_err());
        }
        let mut input = rows();
        input.swap(0, 1);
        assert!(parse_closed_candles(input, 200_000).is_err());
        let mut input = rows();
        input.remove(1);
        assert!(parse_closed_candles(input, 200_000).is_err());
        let mut input = rows();
        input[1] = input[0].clone();
        assert!(parse_closed_candles(input, 200_000).is_err());
        assert!(parse_closed_candles(vec![vec![]], 200_000).is_err());
    }

    #[test]
    fn http_client_uses_server_time_and_filters_the_open_bar() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for body in [
                json!({"serverTime": 120_000}).to_string(),
                serde_json::to_string(&rows()).unwrap(),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                let request = String::from_utf8(request).unwrap();
                if request.starts_with("GET /api/v1/klines?") {
                    assert!(request.contains("symbol=BTCUSDT"));
                    assert!(request.contains("endTime=119999"));
                } else {
                    assert!(request.starts_with("GET /api/v1/time "));
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let client = BinanceThClient {
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap(),
            base_url,
        };
        let snapshot = client.fetch_closed_candles("BTCUSDT", "1m", 3).unwrap();
        assert_eq!(snapshot.candles.len(), 2);
        assert_eq!(snapshot.as_of_ms, 120_000);
        server.join().unwrap();
    }

    #[test]
    fn rate_limits_and_malformed_responses_stop_the_fetch() {
        for (status, body, expected) in [
            ("429 Too Many Requests", "{}", "HTTP 429"),
            ("200 OK", "not-json", "invalid Binance TH JSON"),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base_url = format!("http://{}", listener.local_addr().unwrap());
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut byte = [0];
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                listener
            });
            let client = BinanceThClient {
                client: Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_secs(5))
                    .build()
                    .unwrap(),
                base_url,
            };
            let error = client.fetch_closed_candles("BTCUSDT", "1m", 3).unwrap_err();
            assert!(error.to_string().contains(expected), "{error:#}");
            let listener = server.join().unwrap();
            listener.set_nonblocking(true).unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
    }
}
