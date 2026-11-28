# Run a live model against a listing

The workbench separates model-backed listing extraction, general advice, and fictional price examples. Choose the section that matches your question:

| You want to know… | Use | Where the result comes from |
| --- | --- | --- |
| “What did this seller actually say, and what should I ask them?” | **Read the listing → Extract with AI** | Your model selects quotes from the pasted text. For fields with no usable quote, Rust drafts up to three German questions for you to copy. No second AI call and nothing is sent to the seller. |
| “What should I look for at a viewing generally?” | **Viewing checklist** | Open a project-authored note on service records, cold start, or asking prices. Browsing and switching EN/DE make no AI calls. Optionally select **Use example question → Find checklist answer**: a second Rig agent looks for an exact quote. It does **not** read the pasted listing or saved car. |
| “How does the visit rule decide?” | **Worth a visit? → Explore the three examples** | Rust evaluates hand-annotated fictional listings and their frozen peers. No model or live marketplace supplies these numbers. |

No marketplace accounts or cloud API keys are required for local inference. See the [checkpoint tracker](../ROADMAP.md) for what comes next.

## Run on the Inkling machine

1. Start your local Inkling 2 Mini server in **OpenAI-compatible Chat Completions** mode. Find its base URL (usually ending in `/v1`) and its exact served model ID. For example, on PowerShell, `(Invoke-RestMethod 'http://127.0.0.1:8080/v1/models').data.id` lists IDs for a server at that address without authentication. Use your server's actual address and local credentials if required. The model's display name is not necessarily its API ID.
2. From the **repository root**, if you do not already have a private configuration, run `Copy-Item demo/local.env.template .env` (Linux/macOS: `cp -n demo/local.env.template .env`). Set `LLM_BASE_URL` and `BASE_MODEL` in that private copy. Leave `LLM_API_KEY` blank for an unauthenticated local server; never commit a key. The [template](local.env.template) uses `LLM_DIALECT=llamacpp` and `EXTRACTION_MODE=json`. For another OpenAI-compatible host, try `LLM_DIALECT=openai`. Do **not** set `EMBEDDING_MODEL` merely because you have a chat model.
3. Use Rust **1.97.1 or later**, Cargo, a C/C++ toolchain and CMake (Windows: Visual Studio C++ Build Tools and Windows SDK). A fresh machine needs registry access for the first Cargo build, or a pre-populated Cargo cache. Run `cargo run --locked --manifest-path demo/Cargo.toml` from the root, or choose **Tasks: Run Task → Run local AI workbench** in VS Code. No svarog checkout or database installation is required.
4. Open **http://127.0.0.1:8765** on the same machine. The header shows the *configured* model and retrieval mode. It is not a successful connection test. The browser only contacts this loopback web app; the Rust process contacts your configured model endpoints. Stop the process with Ctrl+C.

**First useful experiment:** change the fictional listing's price, remove the mileage, and click **Extract with AI**. Expect the new price quote, unknown mileage, and “Wie hoch ist der aktuelle Kilometerstand?” in the draft. Put the mileage back and extract again: if the model quotes it, the mileage question disappears. Compare this with opening **Service records · Servicebelege** on the checklist: that note stays the same regardless of your listing. A matching quote proves the words appear, not that the seller is truthful or the extracted field is correct.

## Try the frozen visit verdicts

Start either existing workbench task with your usual configuration. The model service itself can be offline. Open **Worth a visit? → Explore the three examples** and select a listing:

| Frozen case | Expected result |
| --- | --- |
| VW Golf VI · Wien | **Yes**. €5,400 is inside the €4,800–€5,900 sample of five. |
| Alfa Romeo 147 · Graz | **Maybe**. Only three comparables: **not enough data to judge the price**. No range or price position is offered. |
| Mazda MX-5 NB · Linz | **No**. €11,500 exceeds all five asking prices (€7,300–€10,000), and there is no explanation in the fictional listing. |

Use **Inspect the sample prices** or the source link to see where a result came from. All are **asking prices, not sale prices**. The source includes the German listing, an English translation, the peer IDs/prices, snapshot date and rule inputs. A snapshot older than 30 days is marked possibly out of date. Switching examples never changes the pasted listing or a saved inspection; it is not a way to value an actual car.

## Verify the live model

With the workbench still running, open a second terminal at the root and run:

```text
cargo test --locked --manifest-path demo/Cargo.toml --test live_inkling -- --ignored --nocapture
```

The [live acceptance probe](tests/live_inkling.rs) varies a fictional Golf asking price, requires a quote containing that price, checks that absent mileage stays unknown, compares live model-guide coverage with the same hand-annotated vehicle, and verifies a general-guide answer. Set `DEMO_TEST_PORT` if you changed `DEMO_PORT`. **An ordinary test run skips this probe.**

## Try a complete viewing

1. Run **Run local AI workbench with saved cars**. Under **Worth a visit?**, select the **VW Golf VI · Wien**. Below the fictional verdict are three real, page-linked ADAC topics: springs/dampers, oil loss and corrosion. Open **Evidence and German check** for a short original term, English translation and source. These are inspection prompts, **not defects found on the example car**. Select the Alfa for the uncovered case (*unknown*).
2. Select the Golf again and choose **Save example for inspection → Start inspection**. This path does not use a model or live marketplace. Alternatively, with Inkling running, **Extract with AI** on the prefilled Golf and use **Save this preview** after choosing a mode. The eligible quotes and scoped guide are reused without a second inference. The ticket is single-use, held only in server memory for up to 15 minutes (maximum 32 recent previews per instance); restarting expires it. The separate **Extract & save listing** button deliberately performs a fresh extraction.
3. Answer **Looks fine** for identity and **Not sure** for papers. A professional-check recommendation appears; the inspection continues. Answer the suspension card, restart and reopen the saved Golf: the next card is oil loss. A **Problem** on an identity/papers dealbreaker instead stops the inspection. A model guide never determines the buyer's answer.
4. Choose **Download mechanic handoff (.txt)** at any point. The file distinguishes user answers from unconfirmed checks, lists unanswered cards, links the guide pages and includes any professional-check warning. A fictional car is marked as such. Repair costs and price bands stay unknown; there are no photo/video attachments in this checkpoint.

### Model-guide data and the incoming corpus

The [starter pack](corpus/model-guides.json) is a small **reviewed passage index**, not a raw-document ingestion pipeline. Explicit make, model **including generation**, engine designation and year must all match the pack. No guess from year alone; an ambiguous scope or unsupported identity yields no model cards. Guides are used for mechanical preparation only, never Austrian legal classification, automatic diagnosis or price calculation. See the [source review](../docs/research/model-guide-pilot.md).

To test a different reviewed pack, copy the starter structure into a private file, set `MODEL_GUIDE_FILE` to its path and restart. This **replaces**, not merges, the starter. Give each guide explicit aliases and year bounds, a publisher HTTPS URL, a review date, and an ordered list of checks with unique `model-` IDs, physical page, German term/translation and EN/DE prompts. Up to the first three checks are shown in editorial order, not an estimated likelihood or repair-cost ranking. Invalid packs fail startup; an empty guide list deliberately disables model coverage. This format is a pilot adapter, **not** a required format for the owner's forthcoming raw samples. New cars use the new pack; existing inspections retain their original check text and citations.

## Save and resume an inspection

The original task still runs without a database. To enable **Saved cars**, stop that task, then use **Tasks: Run Task → Run local AI workbench with saved cars**. The equivalent command from the repo root is `cargo run --locked --manifest-path demo/Cargo.toml --features saved-cars`. Keep your existing Inkling configuration. The first build also compiles embedded SurrealDB/RocksDB: install the native C++ build tools and LLVM/libclang (on Windows, Visual Studio's C++ Clang component; if needed point `LIBCLANG_PATH` at the directory containing the DLL). No database server is required.

1. Save a preview or choose **Extract & save listing** for a fresh extraction. Only restricted make, year, km and EUR asking price quotes are eligible for storage, plus the trusted model-guide snapshot and answers. Neither raw ads, model free text nor seller contacts are kept.
2. Restart the same task (same database path and account) and select the car under **Cars**. Uncovered and legacy cars keep the four generic cards in their original order. Covered cars start with the two generic dealbreakers, followed by up to three saved guide cards, then invoices and odometer. Reopening does not call either model server.
3. Use **Delete saved car** to remove the record, its answers and access to its export. Previously downloaded files remain yours. The mode is saved; mod scoring is not part of this slice.

`DEMO_ACCOUNT` defaults to `local-buyer`; it is a server-side partition for this trusted loopback demo, **not a login**. `DEMO_CAR_DB` defaults to `data/cars.db`, relative to the starting directory. Keep a custom location outside version control. Run one instance per database at a time. A stale browser cannot overwrite a newer answer; reopen the car if a conflict is reported. Use **Test saved-car restart** for the [real process restart regression](tests/saved_restart.rs), without any live model credentials.

## Retrieval and configuration

- **Chat only:** the three [bilingual, project-authored guide passages](corpus/guide.json) are indexed in memory. BM25 (keyword ranking) selects passages; the guide agent picks a verbatim answer. No lexical match means `unknown` with **no chat request**. The passages are demo material, not licensed buying guides or official Austrian guidance.
- **Hybrid:** set `EMBEDDING_MODEL` to an actual embeddings model ID, and `EMBEDDING_BASE_URL`, `EMBEDDING_DIALECT` and `EMBEDDING_API_KEY` if different from chat. The first guide search embeds the guide; subsequent searches reuse those vectors until restart. Each search embeds the question and combines cosine and BM25 rankings using svarog's reciprocal rank fusion. Configured embedding failures are errors, never a silent downgrade. Reopening an inspection does not run retrieval. Without a separate endpoint, chat's URL and dialect are used. A chat key is not forwarded to a different embedding URL.
- **Extraction:** `json` uses ordinary chat and deserializes the response. `tool` uses Rig's typed `submit` extractor; enable it only if your runtime and chat template support tool calling. Both routes use the live model and the same exact-quote validator. Neither the model nor the listing supplies clickable source URLs.
- **Privacy:** preview and guide questions are not persisted by the demo. Only explicit saves retain a limited fact snapshot and inspection progress. Listing and guide requests are sent to the endpoint **you configure**, whose logging policy is separate. Remove seller contact details before submission. Config changes require a restart; pre-existing environment variables override the file.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Model list works, extraction does not | Confirm the exact model ID, base URL (not the full `/chat/completions` path), key if required, and chat template. Model enumeration alone does not test inference. Use `json` first. |
| Model replies but the page reports invalid JSON | Check your server's chat template, context size and output format. A malformed response is an error. A well-formed response with unsupported quotes yields unknown fields instead. |
| Guide returns unknown | Inspect whether any passage was retrieved. Try a question about service records, cold start or asking prices. An unverifiable quote or source ID is discarded rather than displayed. |
| Guide search reports an embedding failure | Verify the separate `/embeddings` service and supported model, or explicitly clear `EMBEDDING_MODEL` and restart to select chat-only mode. |
| Opening the page from a different host fails | The UI intentionally binds to IPv4 loopback; run the app and browser together. If the model is elsewhere, configure its URL on the backend, not a public bind for the UI. |

**Regression checks:** `cargo test --locked --manifest-path demo/Cargo.toml` runs the [local HTTP protocol tests](src/protocol_tests.rs) against a test-only provider, not Inkling. Add `--features saved-cars` to also test the database workflow. `cargo test --locked --offline --all-targets` at the root tests the original rules. Full document ingestion, live comparables, mod scores, authenticated profiles and purchase contracts remain outside this checkpoint.
