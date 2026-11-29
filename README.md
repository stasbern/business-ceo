# Car Buying Agent · Austria

A local web app that helps a private buyer in Austria decide whether a used car is worth a viewing, what to check and ask, and what it will need once bought. Paste a **willhaben** car link and get a sourced review. Then save the car and get help with parts, repairs and its first service, judged against the tools you own.

It runs on your own machine (`http://127.0.0.1:8765`) as a single Rust program with an embedded database. The language model reads and judges; Rust checks every quoted fact and part number and does all the price arithmetic.

> **Status:** a working prototype built in checkpoints ([roadmap](ROADMAP.md), [history](CHECKPOINTS.md)). Prices are *asking* prices from dated buying guides, not sale prices. Parts data is unofficial. Nothing here is legal or mechanical advice.

## What it does

**Review a posting** (the entry page)
- Paste one willhaben car link. The posting is read once, by one request (or through the pinned willhaben MCP server), with no search or crawling.
- The chat model fills in every fact it can quote: first registration, km, price, engine, owners, Pickerl, service history, VIN and more. Rust keeps a value only if its quote is in the posting and supports it.
- The car is matched to a **buying guide** (VW Golf Mk5–Mk8, Audi A4 B7–B9 and A6 C6–C8, BMW 3 Series E90/F30/G20). You get:
  - the asking price against the guide's market band for that year and mileage;
  - known faults and walk-away findings that apply to this engine and year;
  - viewing checks to take to the car;
  - a German message for the seller (nothing is sent);
  - a downloadable viewing note.
- An illustrative **example Golf** works without any model.

**Saved cars** (stored locally with their VIN, answers and guides)
- **VIN decode:** maker, model year, platform and plant, used by the parts and repair features.
- **Parts:**
  - **Find known parts** filters the owner's parts table to this car. You can see which rows were left out, for example parts for other engines.
  - **Ask the parts assistant** ("front control arm, left") works through a parts playbook for this car.
  - Part numbers are shown only when they come from the parts table, the **parts catalogue** (Auto Parts Catalog on RapidAPI, TecDoc-style), or a **web page** the assistant actually read. A number the model can't back with one of those is dropped.
- **Repair guides:** step-by-step from the factory workshop manual (LEMON Manuals / CHARM), with figures, special tools, torque values and a how-to video search.
  - Each guide says **home job with your tools**, **home job if you get a few tools**, or **workshop job**.
  - One guide per topic. **Search again** replaces it; **Check again with my tools** re-asks only the verdict.
- **First service:** one box per job for a newly bought car, showing only the jobs that fit the car's fuel and gearbox.
  - **Checks** you answer by looking (brakes, tyres, battery, fluids, air filter…), with how-to-check guidance and limits.
  - **Service-book items** decided by when they were last done (oil, filters, brake fluid, timing belt, gearbox oil…). Due is worked out against the car's mileage.
  - Anything to do links its parts, a video and the manual steps. A summary lists all to-dos and their parts.
- **Unsigned purchase draft:** fills the ÖAMTC private-sale contract in your browser. Private details never leave the tab.

**Your tools** (entry page)
- Three kits to tick: basic (ten common tools, the car's jack and wheel brace, axle stands), advanced home mechanic, and garage.
- Add your own tools to any kit, or add them **from a photo** recognised by a vision model.
- Repair guides use the toolkit for their home-or-workshop verdict.

**Advanced tools** (`/workbench`): developer and test pages: model checks, research questions, listing extraction, worksheets.

## How it works

```text
Browser (127.0.0.1 only)
   │
   ▼
car-agent-live  (Rust · axum · Rig)
   ├─ Chat model ........ any OpenAI-compatible server (DeepSeek, a local llama.cpp/oMLX model…)
   ├─ Embedding model ... optional; vector search over the research (e.g. bge-m3 on oMLX)
   ├─ Vision model ...... optional; toolkit photos (e.g. deepseek-flash)
   ├─ Knowledge base .... embedded SurrealDB (RocksDB) in data/kb.db, built from docs/research
   │                      guides, passages (BM25 + vectors), parts table, saved cars, toolkit
   └─ Outside, on demand:
        willhaben (one posting) · Auto Parts Catalog (RapidAPI) · Brave Search + guarded page reads
        LEMON Manuals / CHARM (workshop manuals) · ÖAMTC (contract blank)
```

Design rules that run through the code:
- **The model reads, code decides.** Every extracted fact needs a verbatim quote. Every part number must exist in its source: the parts table, the catalogue response for that exact car variant, or the text of a page that was read. Prices and verdict rules are plain Rust.
- **No guessing.** A missing fact stays unknown. A failed model or provider is reported, never replaced by a made-up answer.
- **Few requests.** Postings are read once. Catalogue responses are cached for good. Manual pages are cached for 30 days. Model answers are stored with the car.

## Quick start

**Prerequisites**
- Rust 1.97.1 or newer (edition 2024) and Cargo.
- A C/C++ toolchain with clang/libclang, for the embedded RocksDB: Xcode Command Line Tools on macOS, `build-essential` and `clang` on Linux, or Visual Studio C++ Build Tools with the Clang component on Windows.
- Optional: Node 22+, for the willhaben MCP server and the PDF draft tests.

**1. Configure.** From the repository root:

```bash
cp -n demo/local.env.template .env
```

Edit `.env` and set at least the chat model:

```dotenv
LLM_BASE_URL=https://api.deepseek.com/v1   # or your local server, e.g. http://127.0.0.1:8000/v1
BASE_MODEL=deepseek-chat                   # the exact id from GET /v1/models
LLM_API_KEY=sk-...                         # blank for a local server without a key
```

**2. Run.** From the repository root:

```bash
cargo run --locked --manifest-path demo/Cargo.toml
```

**3. Open** http://127.0.0.1:8765. Try **Review the example Golf**, which needs no model, then paste a willhaben car link.

In VS Code, **Tasks: Run Task → Run local AI workbench** does the same.

On the first start, the research guides in `docs/research` are imported into `data/kb.db`. With an embedding model, the passages are embedded in the background; search uses keywords until that finishes. To rebuild everything, stop the app and delete `data/kb.db`.

## Configuration

All settings go in `.env` at the repository root. It is git-ignored, and exported shell variables take precedence over it. The [template](demo/local.env.template) documents every setting; the main ones:

| Setting | What it does |
| --- | --- |
| `LLM_BASE_URL`, `BASE_MODEL`, `LLM_API_KEY` | The chat model (OpenAI-compatible `/v1` endpoint and exact model id). Required for anything beyond the example. |
| `LLM_DIALECT` | Request format: blank or `llamacpp` (works with most OpenAI-compatible servers, including oMLX), `deepseek`, or `openai`. |
| `LLM_TIMEOUT_SECS`, `LLM_MAX_TOKENS`, `LLM_TEMPERATURE`, `LLM_REASONING_EFFORT` | Time and output budget per request. Reasoning models need a generous `LLM_MAX_TOKENS` (default 16384). |
| `EMBEDDING_MODEL`, `EMBEDDING_BASE_URL`, `EMBEDDING_API_KEY`, `EMBEDDING_*_TEMPLATE` | Optional vector search over the research. Blank means keyword search only. Changing the model re-embeds on the next start. Use the templates the model expects (bge-m3: `{text}` and `{title}: {text}`; Nomic: `search_query: …` and `search_document: …`). |
| `VISION_MODEL`, `VISION_BASE_URL`, `VISION_API_KEY` | Optional toolkit photo recognition (e.g. `deepseek-flash`). Base URL and key default to the chat model's. |
| `RAPIDAPI_KEY`, `CATALOG_COUNTRY_ID`, `CATALOG_RESERVE` | Optional parts catalogue ([Auto Parts Catalog](https://rapidapi.com/makingdatameaningful/api/auto-parts-catalog); the free plan allows 100 requests a month). Cached in `data/catalog-cache`. Requests stop when RapidAPI reports `CATALOG_RESERVE` (default 5) left. |
| `BRAVE_API_KEY` | Optional web search for the parts assistant ([Brave Search API](https://brave.com/search/api/)). |
| `WILLHABEN_MCP_NODE`, `WILLHABEN_MCP_SCRIPT` | Optional: read postings through the pinned willhaben MCP server (install with **Install pinned willhaben MCP**) instead of one direct HTTPS request. |
| `DEMO_PORT`, `KB_DB`, `BUYER_RESEARCH_DIR` | Port (8765), database location (`data/kb.db`), research folder (`docs/research`). |

The startup log says which of these are on. To test the chat and embedding models without starting the app:

```bash
cargo run --locked --manifest-path demo/Cargo.toml -- --check-models
```

## Privacy and what leaves your machine

- The app listens on **127.0.0.1 only** and refuses requests addressed to any other host name.
- `.env` (your keys) and `data/` (database, caches, installed tools) are git-ignored.
- What is sent out, and only when you use the feature:

| Feature | Sent to |
| --- | --- |
| Reading a posting | willhaben: one request for that posting |
| Anything the model reads | your chat model provider: posting text, research passages, car facts, manual pages, your tool list |
| Toolkit photo | the vision model, once; not stored |
| Parts catalogue | RapidAPI: make, model and part words. Never the VIN. |
| Web search | Brave: search words, never the VIN. Pages are read only from search results or links on pages already read, never from local or private addresses, and willhaben is excluded. |
| Repair guides | LEMON Manuals / CHARM: manual pages |
| Purchase draft | ÖAMTC: the public contract blank is downloaded; your entries stay in the browser |

## Testing

| What | Command (from the repository root) |
| --- | --- |
| App tests (default build) | `cargo test --locked --manifest-path demo/Cargo.toml` |
| App tests incl. the workbench's saved inspections | `cargo test --locked --manifest-path demo/Cargo.toml --features saved-cars` |
| Lint and format | `cargo clippy --locked --manifest-path demo/Cargo.toml --all-targets --features saved-cars -- -D warnings` and `cargo fmt --manifest-path demo/Cargo.toml -- --check` |
| PDF draft (Node 22+) | `node --test demo/tests/purchase-draft.cjs` |
| Pricing-rules crate (offline) | `cargo test --locked --offline --all-targets` |
| Live model check | `cargo run --locked --manifest-path demo/Cargo.toml -- --check-models` |

The app tests use local mock servers for the chat model, embeddings, catalogue, search and manual sites, so they need no keys or network. [CI](.github/workflows/ci.yml) runs the rules crate, both app builds and the PDF tests on every push. The live probes in `demo/tests/live_inkling.rs` are opt-in; see the [demo README](demo/README.md#verify-the-live-model).

## Project layout

```text
.
├── README.md                 this file
├── ROADMAP.md                checkpoints and how each was verified
├── CHECKPOINTS.md            checkpoint history and the offline rules crate
├── Car_Buying_Agent_Austria_Requirements_for_Steps_0_to_2.md   requirements
├── src/, tests/, fixtures/   pricing and routing rules crate (offline, dependency-free)
├── docs/
│   └── research/             buying guides, parts playbook, parts table (CSV): the knowledge base source
├── demo/                     the app (crate car-agent-live)
│   ├── src/
│   │   ├── main.rs           server, settings, workbench routes
│   │   ├── ai.rs             chat agents, prompts and the checks on their answers
│   │   ├── kb/               knowledge base: import, search, saved cars (schema.surql)
│   │   ├── buyer/            buyer page: review, saved cars, parts, repairs, service, toolkit
│   │   ├── catalog.rs        Auto Parts Catalog client and tools
│   │   ├── web.rs            web search and guarded page reads
│   │   ├── manual.rs         workshop-manual reader
│   │   └── vin.rs            VIN decode
│   ├── web/                  buyer and workbench pages (HTML, CSS, JS)
│   ├── tests/                restart, live and PDF tests
│   └── local.env.template    settings template
└── data/                     created at run time (git-ignored): kb.db, catalog-cache, tools
```

## More documentation

- [demo/README.md](demo/README.md): walkthroughs for testers: the two-minute test, posting to draft, the knowledge base, saved cars and parts, live-model checks, troubleshooting.
- [ROADMAP.md](ROADMAP.md): what each checkpoint delivered and how it was verified.
- [Requirements](Car_Buying_Agent_Austria_Requirements_for_Steps_0_to_2.md): the original requirements for steps 0–2.
- [CHECKPOINTS.md](CHECKPOINTS.md): the checkpoint history and the offline rules crate.
