# Run a live model against a listing

This is the model-backed demo, not the offline price example. It has two independent actions: **Extract with AI** sends the text you submit to the configured chat server; **Ask the guide** retrieves passages and sends them with your question to a second Rig agent. The second action searches the guide, not the pasted listing. No marketplace accounts, cloud API keys, or seller contact are required.

## Run on the Inkling machine

1. Start your local Inkling 2 Mini server in **OpenAI-compatible Chat Completions** mode. Find its base URL (usually ending in `/v1`) and its exact served model ID. For example, on PowerShell, `(Invoke-RestMethod 'http://127.0.0.1:8080/v1/models').data.id` lists IDs for a server at that address without authentication. Use your server's actual address and local credentials if required. The model's display name is not necessarily its API ID.
2. From the **repository root**, if you do not already have a private configuration, run `Copy-Item demo/local.env.template .env` (Linux/macOS: `cp -n demo/local.env.template .env`). Set `LLM_BASE_URL` and `BASE_MODEL` in that private copy. Leave `LLM_API_KEY` blank for an unauthenticated local server; never commit a key. The [template](local.env.template) uses `LLM_DIALECT=llamacpp` and `EXTRACTION_MODE=json`. For another OpenAI-compatible host, try `LLM_DIALECT=openai`. Do **not** set `EMBEDDING_MODEL` merely because you have a chat model.
3. Use Rust **1.97.1 or later**, Cargo, a C/C++ toolchain and CMake (Windows: Visual Studio C++ Build Tools and Windows SDK). A fresh machine needs registry access for the first Cargo build, or a pre-populated Cargo cache. Run `cargo run --locked --manifest-path demo/Cargo.toml` from the root, or choose **Tasks: Run Task → Run local AI workbench** in VS Code. No svarog checkout or database installation is required.
4. Open **http://127.0.0.1:8765** on the same machine. The header shows the *configured* model and retrieval mode. It is not a successful connection test. The browser only contacts this loopback web app; the Rust process contacts your configured model endpoints. Stop the process with Ctrl+C.

**First useful experiment:** change the fictional listing's price, remove its mileage, and click **Extract with AI**. Inspect the returned price quote, the unknown mileage and the submitted source. Then ask “Which service invoices should I ask the seller to show?” and **open the source passage**. Try “Welche Servicebelege soll ich vergleichen?” with Deutsch selected. These are instructions for a live test, not canned model outputs. Quotations prove that the words appear in the source, not that the seller is truthful or the model selected the right field.

## Verify the live model

With the workbench still running, open a second terminal at the root and run:

```text
cargo test --locked --manifest-path demo/Cargo.toml --test live_inkling -- --ignored --nocapture
```

The [live acceptance probe](tests/live_inkling.rs) varies a fictional asking price at runtime, requires a quote containing that price, checks that absent mileage stays unknown, and verifies a guide answer against the linked source. It exits unsuccessfully if the model fails those checks. Set `DEMO_TEST_PORT` if you changed `DEMO_PORT`. No keys are passed to the test: the running backend owns the connection. **An ordinary test run skips this probe.**

## Retrieval and configuration

- **Chat only:** the three [bilingual, project-authored guide passages](corpus/guide.json) are indexed in memory. BM25 (keyword ranking) selects passages; the guide agent picks a verbatim answer. No lexical match means `unknown` with **no chat request**. The passages are demo material, not licensed buying guides or official Austrian guidance.
- **Hybrid:** set `EMBEDDING_MODEL` to an actual embeddings model ID, and `EMBEDDING_BASE_URL`, `EMBEDDING_DIALECT` and `EMBEDDING_API_KEY` if different from chat. Configure the query/document prefixes for that embedding model. At startup the demo embeds the guide; at query time it embeds the question and combines cosine and BM25 rankings using svarog's reciprocal rank fusion. Configured embedding failures are errors, never a silent downgrade. Without a separate endpoint, chat's URL and dialect are used. A chat key is not forwarded to a different embedding URL.
- **Extraction:** `json` uses ordinary chat and deserializes the response. `tool` uses Rig's typed `submit` extractor; enable it only if your runtime and chat template support tool calling. Both routes use the live model and the same exact-quote validator. Neither the model nor the listing supplies clickable source URLs.
- **Privacy:** listings, answers and questions are not persisted by the demo. They are sent to the endpoint **you configure**, whose logging policy is separate. Use the fictional sample first; remove seller contact details. This is a local, single-user workbench, not an authenticated public server. Config changes require a restart; pre-existing environment variables override the file.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Model list works, extraction does not | Confirm the exact model ID, base URL (not the full `/chat/completions` path), key if required, and chat template. Model enumeration alone does not test inference. Use `json` first. |
| Model replies but the page reports invalid JSON | Check your server's chat template, context size and output format. A malformed response is an error. A well-formed response with unsupported quotes yields unknown fields instead. |
| Guide returns unknown | Inspect whether any passage was retrieved. Try a question about service records, cold start or asking prices. An unverifiable quote or source ID is discarded rather than displayed. |
| App fails during index initialization | Verify the separate `/embeddings` service and supported model, or explicitly clear `EMBEDDING_MODEL` and restart to select chat-only mode. |
| Opening the page from a different host fails | The UI intentionally binds to IPv4 loopback; run the app and browser together. If the model is elsewhere, configure its URL on the backend, not a public bind for the UI. |

**Regression checks:** `cargo test --locked --manifest-path demo/Cargo.toml` runs the [local HTTP protocol tests](src/protocol_tests.rs) against a test-only provider, not Inkling. `cargo test --locked --offline --all-targets` at the root tests the original rules. Full document ingestion, persistent car files, live comparables, mod scores and purchase contracts are not part of this checkpoint.
