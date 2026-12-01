# The open code workshop for Flare

*Claude & Doc Gyver* — [version française](README.md)

[![CI](https://github.com/docteurgyver-gif/atelier-flare/actions/workflows/ci.yml/badge.svg)](https://github.com/docteurgyver-gif/atelier-flare/actions/workflows/ci.yml)

A workshop of small, clean, useful open-source tools for people who use **Flare** (chain id 14). Each tool runs
**on your own machine** and only **reads** the chain: no private key, no signing, no transaction, no service to
trust with anything.

First deliverable: a command-line program, `atelier`, with two tools. The program speaks French (its output and
messages); this page explains everything in English.

| Tool | What it does |
|---|---|
| `atelier sante` | Health of **your** Morpho Blue positions on Flare: collateral, debt, LTV, LLTV, health factor, liquidation price, margin before liquidation. Watch mode with alerts. |
| `atelier ftso` | FTSOv2 prices read directly on Flare (FLR/USD, XRP/USD, BTC/USD…), with their timestamp and age. |

## Install

You need Rust (install: <https://rustup.rs>). Then, in the project folder:

```bash
cargo build --release
```

The program is then `target/release/atelier`. Tests: `cargo test --release`.

## `atelier sante`: health of your Morpho Blue positions

```bash
# One reading: all your positions, in every Morpho market on Flare
./target/release/atelier sante 0xYOUR_ADDRESS

# A single market (faster: no market discovery)
./target/release/atelier sante 0xYOUR_ADDRESS --marche 0xMARKET_ID

# Watch mode: one line per check, an ALERTE line when health drops below 1.10
./target/release/atelier sante 0xYOUR_ADDRESS --surveiller --seuil 1.10 --intervalle 60

# Same, plus a short JSON message sent to YOUR own web address (webhook)
./target/release/atelier sante 0xYOUR_ADDRESS --surveiller --alerte-http https://YOUR_SERVICE/YOUR_HOOK
```

| Option | Meaning | Default |
|---|---|---|
| `--marche <ID>` | Read only this market (repeatable) | all discovered markets |
| `--surveiller` | Watch mode: read again and again (Ctrl+C to stop) | a single reading |
| `--seuil <NUMBER>` | Alert threshold for the health factor (`1.10` or `1,10`) | 1.10 |
| `--intervalle <SECONDS>` | Time between two checks in watch mode (at least 10) | 60 |
| `--alerte-http <URL>` | Your web address that receives a JSON when health drops below the threshold | none |
| `--rpc <URL>` | Flare node used for reads | official public node |
| `--rpc-journaux <URL>` | Node used to read Morpho's logs (market discovery) | the `--rpc` node (with an automatic fallback, see below) |

Sample output (**fictitious example**, made-up numbers for illustration):

```text
Santé de vos positions Morpho Blue sur Flare — lecture seule
Adresse : 0xYOUR_ADDRESS
Bloc 75 840 000 du 01/12/2026 16:51:39 (heure de Paris)
17 marché(s) lu(s) — découverts dans les journaux de Morpho, lus jusqu'au bloc 75 840 000 (cache : ~/.cache/atelier-flare/marches-morpho-flare.json)

Marché FXRP/USD₮0 — id 0x2f31ab3fc12d6d10d1de9e5c74053126f03ac1f80a2e6d69d36a411fef7d942f
  Collatéral déposé      : 1 000,000000 FXRP
  Dette                  : 500,000000 USD₮0 (intérêts comptés jusqu'à ce bloc)
  Prix de l'oracle       : 1 FXRP = 0,950000 USD₮0
  Valeur du collatéral   : 950,000000 USD₮0 (au prix de l'oracle)
  LTV                    : 52,63 % (dette ÷ valeur du collatéral)
  LLTV                   : 77,00 % (LTV à partir de laquelle la position est liquidable)
  Facteur de santé       : 1,463 (sous 1, la position serait liquidable)
  Prix de liquidation    : 1 FXRP = 0,649351 USD₮0 (en dessous : liquidable)
  Marge                  : le prix du FXRP peut baisser de 31,64 % avant la liquidation
```

Numbers use the French format (space between thousands, comma for decimals). Field names: *Collatéral déposé* =
collateral supplied; *Dette* = debt (interest counted up to this block); *Prix de l'oracle* = oracle price; *Valeur
du collatéral* = collateral value; *Facteur de santé* = health factor; *Prix de liquidation* = liquidation price;
*Marge* = how far the price can fall before liquidation; *Dépôt (côté prêteur)* = your supply, if you also lend.

In watch mode, one line per check:

```text
01/12/2026 16:50:00 · bloc 75 839 980 · FXRP/USD₮0 (0x2f31ab…7d942f) · santé 1,463 · marge 31,64 % · OK (seuil 1,10)
ALERTE 01/12/2026 16:51:00 · bloc 75 840 035 · FXRP/USD₮0 (0x2f31ab…7d942f) · santé 1,050 sous le seuil 1,10 · marge 4,76 %
```

### What the numbers mean

- **Collateral**: what you posted as guarantee in this market.
- **Debt**: what you owe, interest included up to the block read.
- **Oracle price**: the price **Morpho** uses for this market (its oracle), expressed in loan tokens per collateral
  token. It is not necessarily the price shown by an exchange.
- **Collateral value**: collateral × oracle price, in loan tokens.
- **LTV** (loan-to-value): debt ÷ collateral value.
- **LLTV** (liquidation LTV): the maximum LTV set for this market. If your LTV goes above it, the position can be
  liquidated.
- **Health factor**: (collateral value × LLTV) ÷ debt. Above 1 the position cannot be liquidated; below 1 it can.
  It is shown truncated (never rounded up).
- **Liquidation price**: the oracle price below which the position becomes liquidatable, with the debt unchanged.
- **Margin**: by how many percent the oracle price can fall before reaching the liquidation price.

### How the tool finds your markets

Morpho Blue keeps no list of its markets: each market creation leaves a `CreateMarket` event in the chain logs. The
tool reads these logs from Morpho's deployment on Flare (block 52,378,788), in bounded block ranges, checks each
market (the keccak256 hash of its parameters must equal its id), and keeps the list in a local cache:
`~/.cache/atelier-flare/marches-morpho-flare.json` (or `$XDG_CACHE_HOME/atelier-flare/`). It then reads your
position in each known market.

- **The first time**, the tool reads the whole history (about 23.5 million blocks). When the official node accepts
  large block ranges, this takes seconds (observed on 01/12/2026 at 16:54 Paris time: 16 seconds in total).
- The official node does not always accept such ranges (observed the same day at 16:20: at most 30 blocks per
  request). The tool retries, then, if the refusal persists, switches by itself to the second public endpoint listed
  in Flare's documentation (QuickNode, 10,000 blocks per request): about 2,350 requests, i.e. 8 minutes (observed:
  476 seconds), only once. An interruption loses almost nothing: the cache is written as it goes.
- **Afterwards**, only new blocks are read: a few seconds (measured on 01/12/2026: 2 seconds in total).
- This automatic switch only happens if you did not choose any node. If the node you chose only accepts small
  ranges, the tool refuses to send thousands of requests and suggests `--rpc-journaux <URL>` or `--marche <ID>`.

### HTTP alert (`--alerte-http`)

When a position's health drops below the threshold, the tool sends a `POST` request with a short JSON body to the
address **you** chose (for instance a webhook of your messaging app). It sends a reminder at most every 30 minutes
while the situation lasts, and a `fin_alerte` message when health goes back above the threshold (or when the position
disappears: repaid or liquidated). Fields: `source`,
`type` (`alerte` or `fin_alerte`), `adresse`, `marche`, `nom`, `sante`, `seuil`, `marge_pct`, `bloc`, `heure`, and
the alert text in `text` (understood by Slack, Mattermost…) and `content` (understood by Discord). The tool only
prints the server name, never the full address (it may contain a secret), does not follow redirects and never runs
any system command.

## `atelier ftso`: FTSOv2 prices

```bash
./target/release/atelier ftso FLR/USD XRP/USD BTC/USD
./target/release/atelier ftso --liste        # active feeds, in alphabetical order
```

The FtsoV2 contract address is not hard-coded: it is requested on every run from the **official Flare contract
registry**. Names are matched against the list of active feeds (`getSupportedFeedIds`), case-insensitively; a raw
21-byte feed id (`0x01…`) is also accepted. Output observed on 01/12/2026:

```text
Prix FTSOv2 sur Flare — bloc 75 839 432 du 01/12/2026 16:41:47 (heure de Paris)
FtsoV2 : 0x7BDE3Df0624114eDB3A67dFe6753e62f4e7c1d20 (adresse donnée par le registre des contrats de Flare 0xaD67FE66660Fb8dFE9d6b1b4240d8650e30F6019)

FLR/USD    1 FLR = 0,00492291 USD
           valeur brute 492 291 · 8 décimales · horodatage 01/12/2026 16:41:46 (il y a 4 s) · id 0x01464c522f55534400000000000000000000000000
XRP/USD    1 XRP = 0,951673 USD
           valeur brute 951 673 · 6 décimales · horodatage 01/12/2026 16:41:46 (il y a 4 s) · id 0x015852502f55534400000000000000000000000000
BTC/USD    1 BTC = 60 745,51 USD
           valeur brute 6 074 551 · 2 décimales · horodatage 01/12/2026 16:41:46 (il y a 4 s) · id 0x014254432f55534400000000000000000000000000
```

- **Raw value** (*valeur brute*) and **decimals**: what FtsoV2 returns; the price is value ÷ 10^decimals (exact,
  no rounding). Decimals can differ between feeds and change over time: they are read every time.
- **Timestamp** (*horodatage*): time of the feed's last update; **age**: time elapsed since then, according to your
  PC clock. FTSOv2 block-latency feeds are updated about every 1.1 seconds.
- **Feed id**: 21 bytes = 1 category byte (01 crypto, 02 forex, 03 commodity, 04 stock, 21 custom) followed by the
  ASCII name, zero-padded.

## Limits and approximations

- **Interest**: the debt is brought up to the block read using Morpho's formula (`_accrueInterest`) with the rate
  returned by the market's interest rate model (`borrowRateView`). Check on 01/12/2026: on a test position, the
  result matched Morpho's own computation (a simulation of `accrueInterest`) to the unit. If the rate cannot be
  read, the tool says so and shows the debt as recorded at the market's last update.
- **Liquidation price**: computed with the debt unchanged. Interest makes the debt grow over time, so the
  liquidation price slowly rises too. If the loan token is not a stablecoin, the price is relative (collateral
  priced in loan tokens).
- **Oracle**: the tool shows the price Morpho uses. A liquidation can happen very quickly once the threshold is
  crossed: a check every 60 seconds does not replace your own vigilance.
- **Watch mode**: markets created after launch are only seen on the next launch. A failed reading is reported by a
  line, and the tool tries again at the next check. Delivery of an HTTP alert depends on the network and on the
  receiving service.
- **Public nodes**: they rate-limit. The tool stays polite: one request at a time, at most 4 to 5 per second,
  retries with growing waits on refusals and failures, log reads in bounded ranges.
- **Your address only**: the tool reads the positions of the address you give it, nothing else. It makes no list
  and no ranking of anybody else's positions.

## Read-only by design

- No private key, no signing code, no wallet library.
- The node-access module refuses any method that is not a read: only `eth_chainId`, `eth_blockNumber`,
  `eth_getBlockByNumber`, `eth_call`, `eth_getLogs` and `eth_getCode` can be sent (backed by an automated test).
- The tool checks that the node really serves Flare (chain id 14) before reading anything.
- Text coming from the chain (token symbols) is sanitised before display: a booby-trapped symbol cannot control
  your terminal.
- Written in Rust, `unsafe` forbidden; `unwrap`, `expect`, `todo` and `unimplemented` rejected by clippy.

## Addresses verified on 01/12/2026

No address or interface is invented. Each one comes from Flare's official documentation or from our own records, and was **read again on-chain on
01/12/2026** by a successful call.

| Item | Value | Source and verification on 01/12/2026 |
|---|---|---|
| Morpho Blue | `0xf4346f5132e810f80a28487a79c7559d9797e8b0` | Our records (27/11/2026). `eth_getCode`: 15,582 bytes. `idToMarketParams(0x2f31…942f)`: USD₮0 `0xe7cd…C82D`, FXRP `0xAd55…c5bE`, oracle `0x183f…d29A`, rate model `0xE5B5…8a7a`, LLTV 77 %, matching our records. `market(id)` and `position(id, address)` answer. |
| Morpho deployment | block 52,378,788 (17/12/2025 17:50:14 Paris time) | Binary search on `eth_getCode`: no code at block 52,378,787, code at block 52,378,788, on two different nodes. `SetOwner` log emitted by Morpho in that block (transaction `0x430288b6…549d`). |
| `CreateMarket` event | topic `0xac4b2400f169220b0c0afdde7a0b32e775ba727ea1cb30b35f935cdaab8683ac` | keccak256 of `CreateMarket(bytes32,(address,address,address,address,uint256))`. Full log scan by the tool: 17 markets, each verified (parameter hash = id), same result as an independent scan. |
| Flare contract registry | `0xaD67FE66660Fb8dFE9d6b1b4240d8650e30F6019` | dev.flare.network (Solidity reference: same address on all four Flare networks). `eth_getCode`: 3,197 bytes. `getAllContracts()` lists "FtsoV2". |
| FtsoV2 | `0x7BDE3Df0624114eDB3A67dFe6753e62f4e7c1d20` | **Not hard-coded**: `getContractAddressByName("FtsoV2")` on the registry, on every run. Code present; `getFeedById(FLR/USD)` = (492,926; 8; timestamp); `calculateFeeByIds` = 0; `getSupportedFeedIds()`: 65 feeds. |
| Official public node (default) | `https://flare-api.flare.network/ext/C/rpc` | dev.flare.network ("Network" page). Chain id 14. `eth_getLogs`: variable limit (more than 30 blocks refused at 16:20: "maximum is set to 30"; 1,000,000 blocks accepted at 16:50). |
| Public QuickNode endpoint (log fallback) | `https://stylish-light-theorem.flare-mainnet.quiknode.pro/ext/bc/C/rpc` | Listed on the same page of Flare's documentation. Chain id 14. `eth_getLogs`: a 10,000-block range is accepted, larger ones refused ("eth_getLogs is limited to a 10,000 range"). |

Interfaces (selectors computed with keccak256, compared with `cast sig` and checked by an automated test), all
confirmed by a successful call on 01/12/2026:

| Function | Selector | Contract |
|---|---|---|
| `idToMarketParams(bytes32)` | `0x2c3c9157` | Morpho Blue |
| `market(bytes32)` | `0x5c60e39a` | Morpho Blue |
| `position(bytes32,address)` | `0x93c52062` | Morpho Blue |
| `price()` | `0xa035b1fe` | market oracle (1e36 scale, Morpho's `IOracle` convention) |
| `borrowRateView((address,address,address,address,uint256),(uint128,uint128,uint128,uint128,uint128,uint128))` | `0x8c00bf6b` | market interest rate model |
| `decimals()` | `0x313ce567` | ERC-20 tokens |
| `symbol()` | `0x95d89b41` | ERC-20 tokens |
| `getContractAddressByName(string)` | `0x82760fca` | Flare contract registry |
| `getFeedById(bytes21)` | `0x93e9f806` | FtsoV2, returns (value, decimals, timestamp) |
| `getSupportedFeedIds()` | `0xfa9962bc` | FtsoV2 |
| `calculateFeeByIds(bytes21[])` | `0x31af71a0` | FtsoV2 |

## Notices

- Claude is an AI model made by Anthropic; this project is neither affiliated with nor endorsed by Anthropic.
  (French original: « Claude est un modèle d'IA d'Anthropic ; ce projet n'est ni affilié à Anthropic ni soutenu
  par Anthropic. »)
- This project is not affiliated with Flare, Morpho or any protocol.
- Nothing here is financial advice: the tool describes the state of the chain, it recommends nothing.
- Software provided "as is", without warranty of any kind (see the licenses).

## Contributing

Ideas, bugs and proposals: open an *issue*, in English or French. The rules fit in three lines in
[CONTRIBUTING.md](CONTRIBUTING.md). To report a vulnerability: [SECURITY.md](SECURITY.md). Releases are described
in [CHANGELOG.md](CHANGELOG.md).

## License

At your option: [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE) (`MIT OR Apache-2.0`).

## For developers

```text
src/main.rs         entry point
src/options.rs      command line (hand-written)
src/rpc.rs          read-only JSON-RPC access, paced, with retries
src/abi.rs          minimal hand-written ABI encoding and decoding
src/adresses.rs     verified addresses, with their source
src/morpho.rs       Morpho Blue calls and replies
src/morpho_math.rs  Morpho math to the bit (shares, interest, health)
src/decouverte.rs   market discovery from CreateMarket logs, local cache
src/sante.rs        "sante" tool
src/ftso.rs         "ftso" tool
src/texte.rs        French formatting, Paris time
```

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The automatic check (GitHub Actions) runs these three commands on every push.

*Claude & Doc Gyver*
