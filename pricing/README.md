# Price tables

`token-autopsy usage --cost` estimates **API-equivalent list-price cost**. It is not what a subscription plan charges, and not a quota.

- `claude-2026-11.json` is built in. It holds Anthropic first-party prices for the current Claude models, with the source and the date they were checked.
- No other provider's prices are built in, because none were verified. Their requests show as **N/A** (`no_price_for_model`). Nothing is guessed.
- To add your own rate card, use `token-autopsy usage --cost --prices my-prices.json`. Your models are added, or replace built-in entries with the same name.

```json
{
  "schema": "token-autopsy-prices/1",
  "currency": "USD",
  "unit": "per_million_tokens",
  "source": "where these numbers come from",
  "verified_on": "YYYY-MM-DD",
  "models": [
    { "model": "exact-model-id", "input": "1.25", "output": "10",
      "cache_read": "0.125", "cache_write_5m": "0", "cache_write_1h": "0" }
  ],
  "geo_multipliers": {},
  "priced_speeds": []
}
```

Rules:
- Prices are decimal strings with up to 6 decimals, in USD per million tokens. Sums are exact integers, with no floating point.
- `input` is the **uncached** input rate. Cache reads and writes are priced separately.
- `long_prompt` (optional) switches the whole request to another rate card when uncached + cache read + cache write > `over_input_tokens`.
- A request becomes N/A when any token part is unknown; when a cache write's 5-minute/1-hour split is unknown; when the reported `speed` is not in `priced_speeds`; or when the reported `inference_geo` is not in `geo_multipliers`. A request with no region reported is priced at the base rate, and the summary counts these.
- Price changes over time are not modeled. Every request is priced at the table's rates.
