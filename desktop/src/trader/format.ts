export const number = (value: number, digits = 2) =>
  new Intl.NumberFormat('en-US', {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(value);
export const time = (timestamp: number) =>
  new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    timeZone: 'UTC',
  }).format(timestamp);
export const date = (timestamp: number) =>
  new Intl.DateTimeFormat('en-GB', {
    day: '2-digit',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
    timeZone: 'UTC',
  }).format(timestamp);
export function quoteAsset(symbol: string) {
  return ['USDT', 'USDC', 'THB', 'BTC', 'ETH'].find((asset) => symbol.endsWith(asset)) ?? 'quote';
}
