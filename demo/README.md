# Test the buyer UI

Run the VS Code task **Run buyer review**, open **http://127.0.0.1:8765/** and press **Review the example Golf**. You do not need to enter comparable cars, workshop quotes, a budget, or model settings to try the sample.

### A two-minute user test

1. Read the first card: the **illustrative** 2016 Golf asks **€9,500**. In the **supplied Austrian guide**, the middle asking price for 19 cars first registered in 2015–2016 with at least 150,000 km is **€9,000**. The €500 difference is not a recommended discount. Open **Where did that comparison come from?** to see the middle half (€6,900–€11,000), date, and exact table row.
2. Copy the German seller message, or choose **Start viewing checks**. Mark a coolant concern and finish the other checks. The next step is to verify the issue before making an offer, not to assume a diagnosis or automatically deduct a foreign workshop figure. **Download viewing note** keeps the result, answers and citations; the quick review itself is not a saved car file.
3. Use **Review another listing → Use pasted text or a saved posting** and paste an advert. Try changing the example price to €12,000: the gap becomes €3,000. Try 80,000 km: the corresponding group has only three cars and should not produce a price judgment. A Mk8 must not inherit Mk7 guidance.

### One posting to an unsigned draft

1. Paste a **full HTTPS willhaben used-car posting** into the home page and select **Review this link**. Share query and fragment are removed. A permitted import reads only that ad; prices still come from your supplied research. If permission is absent, a page is blocked, or its layout is unreadable, the paste panel opens with the link intact. Pasted content is explicitly labeled **link not verified**; uncheck the link to review unrelated text. No login, retry, marketplace search, or contact lookup.
2. **Reproduce autofill without access to willhaben:** enter `https://www.willhaben.at/iad/gebrauchtwagen/d/auto/fixture-9000000000000001/` in the link box (invented ID; **do not authorize or visit it**). Under **Use pasted text or a saved posting**, select the [synthetic HTML](tests/fixtures/willhaben-synthetic.html) and **Review saved posting**. Expect April 2016, **167,000 km, €9,750**; with the original mirrored guide, €750 above its dated group median. A different ID must fail. Raw HTML is used transiently on the loopback workbench, not executed or saved. The source panel shows the whitelisted values; unknown dates are not treated as fresh.
3. **Start viewing checks**: try **Concern**, **Concern**, **Not sure**. For the first two, choose **Document verified defect** and enter a specific defect and a report/invoice reference. **Keep in note and draft** carries it forward without retyping. An uncertain observation, or a concern without documentation, stays in the viewing note only. On the example car the eventual PDF is visibly marked **MUSTER**.
4. Open **Prepare an unsigned purchase draft**. Check the prefilled vehicle data, correct anything unclear against the papers, and enter the agreed price **only if actually agreed**. Optional buyer/seller details, VIN and the PDF stay in this tab, not in the model, server or saved car. Select your unmodified **September 2026 blank private-sale PDF**, downloaded yourself from [ÖAMTC](https://www.oeamtc.at/thema/autokauf/kaufvertrag-zur-verwendung-zwischen-privatpersonen-16183846). Confirm review, then **Prepare unsigned PDF → Download unsigned PDF**. Open the file: both defects and evidence appear; the annex includes vehicle details. No uncertain defect, preselected terms or signatures. Edits invalidate the previous download; starting another review clears the private form. Complete all unresolved entries and review the terms with the other party. Not for dealer sales; this is not a legal review or an executed contract.

**Live access is off by default.** Willhaben publishing a link is not permission. Only if the operator already has the required rights-holder and marketplace permission for these individual ads, configure their exact numeric IDs in `WILLHABEN_AUTHORIZED_IDS` (comma-separated, no wildcard) and restart. The buyer then supplies the actual full link; no ID, target, tool, proxy or credentials can be enabled by the page. A changed form/layout fails closed. [Access and template findings](../docs/research/RT-2-single-posting-and-contract.md).

**Regression checks:** the ordinary Rust suite covers import/transport/fallback without external access. With Node 22+, **Test unsigned purchase draft** runs three independent offline PDF checks using an original test form. Optionally point `OEAMTC_BLANK_PDF` at your own unmodified blank to run the fourth real-form check; nothing is uploaded or written. Node is not required to run the app.

### Put the research on the right machine

Mirror **Buying_Guide_VW_Golf_Mk7_20122020_Austria.md** and **oem-part-lookup-playbook.md** into **docs/research on the machine running the Rust workbench**, under their original names. If Inkling/Nomic run on another host, they do not need a copy: Rust sends the selected passages to the configured endpoints. Use `BUYER_RESEARCH_DIR` for a different local directory. Restart after updating files. These operator-supplied documents are read at runtime, not compiled into the binary. Missing documents or changed/unrecognized table layouts yield unavailable evidence, never synthetic prices.

The quick review reads the guide’s **year × mileage** market table, not a raw CSV or a live marketplace. It extracts the asking price, mileage and **first registration** from explicit text; a build year alone does not select a price group. It covers the named Mk7, not other generations, Sportsvan or Cabrio. Guide labels are the author’s research assessments, not independently verified diagnoses. The OEM playbook supplies lookup **procedure**, not a confirmed part or diagram; the buyer page does not execute commands in either document.

With Inkling configured, ambiguous pasted text can be submitted for quoted extraction. The basic price comparison does not wait for inference on clear inputs. A matched car gets a background research tip: Nomic ranks applicable guide passages (if configured), Inkling selects a quote, and Rust checks it against the returned source. The parts follow-up uses a separate playbook index. With neither service configured, the page still works and labels passages as local research excerpts. A failed configured provider is reported without replacing it with a fake AI result.

## Advanced tools (optional)

The previous multi-panel interface is now **Advanced tools** at **/workbench**. The sections below refer to that page unless stated otherwise. Saved-car workflows, the model connectivity check and manual worksheet remain available there; none is a prerequisite for the buyer test.

The workbench separates model-backed listing extraction, general advice, and fictional price examples. Choose the section that matches your question:

| You want to know… | Use | Where the result comes from |
| --- | --- | --- |
| “What did this seller actually say, and what should I ask them?” | **Read the listing → Extract with AI** | Your model selects quotes from the pasted text. For fields with no usable quote, Rust drafts up to three German questions for you to copy. No second AI call and nothing is sent to the seller. |
| “What should I look for at a viewing generally?” | **Viewing checklist** | Open a project-authored note on service records, cold start, or asking prices. Browsing and switching EN/DE make no AI calls. Optionally select **Use example question → Find checklist answer**: a second Rig agent looks for an exact quote. It does **not** read the pasted listing or saved car. |
| “How does the visit rule decide?” | **Worth a visit? → Explore the three examples** | Rust evaluates hand-annotated fictional listings and their frozen peers. No model or live marketplace supplies these numbers. |
| “What could I offer after the inspection?” | **Saved cars → Negotiation worksheet** | Rust calculates from the stored answers, comparable asks and documented estimates. Only new explicit fictional examples are seeded with demo evidence. |
| “What does this car's buying guide say?” | **Ask AI about this car’s guide** | Nomic (if enabled) ranks only the saved model-guide notes; Inkling selects a verbatim excerpt from the reviewed buyer instructions, linked to the underlying publisher page. This is not a diagnosis or a quotation of the PDF itself. |

No marketplace accounts or cloud API keys are required for local inference. See the [checkpoint tracker](../ROADMAP.md) for what comes next.

## Run on the Inkling machine

1. Start your local Inkling 2 Mini server in **OpenAI-compatible Chat Completions** mode. Find its base URL (usually ending in `/v1`) and its exact served model ID. For example, on PowerShell, `(Invoke-RestMethod 'http://127.0.0.1:8080/v1/models').data.id` lists IDs for a server at that address without authentication. Use your server's actual address and local credentials if required. The model's display name is not necessarily its API ID.
2. From the **repository root**, if you do not already have a private configuration, run `Copy-Item demo/local.env.template .env` (Linux/macOS: `cp -n demo/local.env.template .env`). Set `LLM_BASE_URL` and `BASE_MODEL` in that private copy. Leave `LLM_API_KEY` blank for an unauthenticated local server; never commit a key. The [template](local.env.template) uses `LLM_DIALECT=llamacpp` and `EXTRACTION_MODE=json`. For another OpenAI-compatible host, try `LLM_DIALECT=openai`. Do **not** set `EMBEDDING_MODEL` merely because you have a chat model.
3. Use Rust **1.97.1 or later**, Cargo, a C/C++ toolchain and CMake (Windows: Visual Studio C++ Build Tools and Windows SDK). A fresh machine needs registry access for the first Cargo build, or a pre-populated Cargo cache. Run `cargo run --locked --manifest-path demo/Cargo.toml` from the root, or choose **Tasks: Run Task → Run local AI workbench** in VS Code. No svarog checkout or database installation is required.
4. Open **http://127.0.0.1:8765** on the same machine for the buyer UI, or **/workbench** for advanced tools. The advanced header shows the *configured* model and retrieval mode, not a successful connection test. Stop the process with Ctrl+C.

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

**Inkling and Nomic together:** keep `BASE_MODEL` and `LLM_BASE_URL` pointed at your existing Inkling chat server. Set `EMBEDDING_MODEL` to Nomic's exact served ID and `EMBEDDING_BASE_URL` to its OpenAI-compatible base URL (not the full `/embeddings` path). If it is on another server, supply its own key only if required. Do not copy a chat key into chat prompts or URLs. Compare your existing local settings with the [updated template](local.env.template); a template update does not overwrite your configuration. For [Nomic Embed Text v1.5](https://huggingface.co/nomic-ai/nomic-embed-text-v1.5) use `search_query: {text}` and `search_document: {title}: {text}` unless your serving layer already adds them. Other variants may use different instructions; German semantic quality depends on the actual model, not just its name.

**To test the two providers, run Tasks: Run Task → Verify live Inkling + Nomic. No workbench needs to be running.** The task starts a one-shot check from the repository root, loading the root `.env` on every run. It connects directly to `LLM_BASE_URL` for chat and `EMBEDDING_BASE_URL` for embeddings. A blank embedding base intentionally shares the chat base. As with the server, exported environment variables take precedence over values in the file; unset a stale shell override if the destination is unexpected. The probe prints the two resolved origins (scheme, host and port), not secrets. To run the same check without the test runner, use `cargo run --locked --manifest-path demo/Cargo.toml -- --check-models` from the repository root.

**To test the running browser app**, restart it after changing its configuration, then choose **Test chat + embeddings**. It uses the same retrieval and citation check through the workbench. Passing means both inference calls worked and the returned quote matched the service-records note; it does not establish model identity or general answer quality. The browser reuses its document-vector cache, while each standalone invocation starts fresh. No embedding model configured means no provider calls, not a pass. No hosted fallback.

For **chat extraction and general-guide Q&A only**, run from a second terminal at the root:

```text
cargo test --locked --manifest-path demo/Cargo.toml --test live_inkling live_extraction_and_rag -- --ignored --nocapture
```

This separate [extraction probe](tests/live_inkling.rs) calls the **workbench**, not a model's `/v1` API. It varies a fictional Golf price and verifies the extraction and citation. By default it uses loopback with `DEMO_TEST_PORT`, otherwise the configured `DEMO_PORT`, otherwise 8765. For a forwarded or proxied workbench you can set `DEMO_TEST_BASE_URL` explicitly; it must point at the app, not Inkling or Nomic. These test settings can be in the repository-root `.env` or the environment. They do not affect provider destinations or expose the web UI on a network interface. An ordinary test run skips both live probes.

## Try a complete viewing

1. Run **Run local AI workbench with saved cars**. Under **Worth a visit?**, select the **VW Golf VI · Wien**. Below the fictional verdict are three real, page-linked ADAC topics: springs/dampers, oil loss and corrosion. Open **Evidence and German check** for a short original term, English translation and source. These are inspection prompts, **not defects found on the example car**. Select the Alfa for the uncovered case (*unknown*).
2. Select the Golf again and choose **Save example for inspection → Start inspection**. This path does not use a model or live marketplace. Alternatively, with Inkling running, **Extract with AI** on the prefilled Golf and use **Save this preview** after choosing a mode. The eligible quotes and scoped guide are reused without a second inference. The ticket is single-use, held only in server memory for up to 15 minutes (maximum 32 recent previews per instance); restarting expires it. The separate **Extract & save listing** button deliberately performs a fresh extraction.
3. Answer **Looks fine** for identity and **Not sure** for papers. A professional-check recommendation appears; the inspection continues. Answer the suspension card, restart and reopen the saved Golf: the next card is oil loss. A **Problem** on an identity/papers dealbreaker instead stops the inspection. A model guide never determines the buyer's answer.
4. Choose **Download mechanic handoff (.txt)** at any point. The file distinguishes user answers from unconfirmed checks and includes the current worksheet and evidence. Unanswered or unpriced findings are not assumed free. There are no photo/video attachments.

## Try the negotiation worksheet

1. In **Run local AI workbench with saved cars**, save a **new frozen Golf example**. It has five fictional tier-one asking prices and two separately labeled **invented exercise estimates** (not ADAC or workshop prices). Existing pre-checkpoint cars are not silently backfilled; create a new example to reproduce this demonstration.
2. Answer **Problem** for suspension, **Not sure** for oil loss, and **Looks fine** for everything else. The worksheet should show a €5,400 median. The ceiling is €5,400 − €300 = **€5,100**; the fair floor is €5,400 − €550 − €300 = **€4,550**. A lower price is a great deal under the example rule; above the ceiling the advice is walk away. Only the confirmed suspension observation supplies a bilingual argument. Open its estimate source and compare it with the export.
3. Set purchase budget **€4,800** and reserve **€650**. Expect two separate warnings: ceiling exceeds purchase budget by €300; known high repair exposure exceeds reserve by €200. Budgets are per car and do not change the market arithmetic. Blank workshop budget is unknown; explicit zero plus a fixable repair the buyer cannot do is *walk away for you*. Strict single/combined thresholds default to **above** 30% / 50%; equality is not a stop.
4. Remove the suspension estimate: the numeric band disappears. Replace it with a dated quote linked to a public HTTPS source or an anonymous `quote:Q-42` reference: it recalculates. Marking a dealbreaker **Problem** on a fresh car suppresses all offers. **Not sure** on a dealbreaker requires a professional check; any displayed range is conditional on it being cleared, not an estimate of resolving the document or identity issue.

**Real cars:** start with **no** sample or repair prices. Manually record at least five distinct same-model/same-generation asks, dates and links; the app rejects duplicate IDs/normalized URLs but cannot recognize two different ads for the same car. Exclude the subject and cross-posts yourself. Classify a model observation as fixable/cosmetic only with supporting evidence. Uncertain costs affect the lower bound only; unsupported observations (including unresolved generic records/odometer issues) block pricing. No media, automatic diagnosis, automatic quote verification or live marketplace search is implied. Old evidence is flagged after 30 days. Integer-cent medians round half cents down. Edits use the saved car's revision; stale writes fail rather than overwrite newer answers.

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
- **Privacy:** guide questions are not persisted by the demo. Explicit saves retain limited facts, guide evidence, observations and any manually entered prices, references and budgets. Do not put personal details in source URLs or quote references. Source URLs are recorded, not fetched. Saved-guide questions use only the buyer's question and the guide; the backend never inserts financial data or inspection answers into the model prompt. Model servers have their own logging policies. Config changes require a restart; pre-existing environment variables override the file.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Model list works, extraction does not | Confirm the exact model ID, base URL (not the full `/chat/completions` path), key if required, and chat template. Model enumeration alone does not test inference. Use `json` first. |
| Model replies but the page reports invalid JSON | Check your server's chat template, context size and output format. A malformed response is an error. A well-formed response with unsupported quotes yields unknown fields instead. |
| Guide returns unknown | Inspect whether any passage was retrieved. Try a question about service records, cold start or asking prices. An unverifiable quote or source ID is discarded rather than displayed. |
| Guide search reports an embedding failure | Verify the separate `/embeddings` service and supported model, or explicitly clear `EMBEDDING_MODEL` and restart to select chat-only mode. |
| Opening the page from a different host fails | The UI intentionally binds to IPv4 loopback; run the app and browser together. If the model is elsewhere, configure its URL on the backend, not a public bind for the UI. |

**Regression checks:** `cargo test --locked --manifest-path demo/Cargo.toml` runs the [local HTTP protocol tests](src/protocol_tests.rs) against a test-only provider, not Inkling. Add `--features saved-cars` to also test the database workflow. `cargo test --locked --offline --all-targets` at the root tests the original rules. Full document ingestion, live comparables, mod scores, authenticated profiles and purchase contracts remain outside this checkpoint.
