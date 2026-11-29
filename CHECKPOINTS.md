# Checkpoint history

The project grew in numbered checkpoints. This is the log as it stood at checkpoint 11; later work (parts catalogue, web search, toolkit, first service) is described in the [README](README.md). The [roadmap](ROADMAP.md) tracks verification per checkpoint.

**Start here: [try the buyer UI](demo/README.md#a-two-minute-user-test).** Run **Run buyer review**, open **http://127.0.0.1:8765/** and select **Review the example Golf**. Get the price in context, a message for the seller and up to three checks. No worksheet to fill in. The old workbench is behind **Advanced tools**.

**Track the work:** the [checkpoint roadmap](ROADMAP.md) lists what's verified, what's next, and a buyer-facing test for each milestone.

**Checkpoint 11 — [the chat model reads the posting; the research is a knowledge base](demo/README.md#the-research-knowledge-base).** All research guides in `docs/research` are loaded into an embedded SurrealDB (`data/kb.db`, no server) as typed rows (price bands, known faults, checks, walk-away rows, recalls, costs) plus BM25 + Nomic-vector passages. A linked posting is read once and Inkling fills every field it can quote (Erstzulassung, km, price, engine, Vorbesitzer, Pickerl, service, unfallfrei, FIN, damage, equipment…); Rust keeps only values its quote supports. Inkling then picks the guide and the known faults that fit the car; code does all prices. The regex extractors and the demo notes (`guide.json`) are gone.

**Checkpoint 10 — [posting link → sourced review → unsigned ÖAMTC PDF](demo/README.md#one-posting-to-an-unsigned-draft).** Enter just the willhaben car link. The specified willhaben MCP reads that one ad; if the tool is not installed, the app uses a direct HTTPS GET. The buyer never has to copy the description. Twelve additional Audi, BMW and Golf guides provide their own market rows and viewing checks. The draft button obtains the blank from ÖAMTC; no template upload, seller contact or signature.

**Checkpoint 07 — [negotiation worksheet](demo/README.md#try-the-negotiation-worksheet):** use saved observations, dated asks and repair estimates to calculate and explain an offer range or a walk-away decision. Budgets stay separate from the comparable-car median. [Check Inkling + Nomic](demo/README.md#verify-the-live-model), then ask for a cited answer from the guide saved for a particular car; neither model calculates prices.

**Checkpoint 06 — [try a complete viewing](demo/README.md#try-a-complete-viewing):** get model-specific checks, save the reviewed preview without a second model call, take the checklist to a viewing, and download a mechanic handoff. Use the fictional Golf to test the entire saved inspection without an available model. Real guide evidence and fictional prices remain separately labeled.

**Checkpoint 05 — [worth a visit?](demo/README.md#try-the-frozen-visit-verdicts):** choose a fictional listing in the workbench to see its daily-mode verdict, reason and dated comparable asking prices. Thin samples produce no price position. No AI or marketplace request is made by this panel.

**Checkpoint 04 — [this car vs. general advice](demo/README.md):** listing previews now include German follow-up questions derived from gaps in the extraction. The separate viewing checklist can be read directly; using AI to find a quote in it is optional.

**Checkpoint 03 — [save and resume a viewing](demo/README.md#save-and-resume-an-inspection):** an optional embedded database keeps the visit decision and each inspection answer. Reopening a car reads the saved record, not the model or a marketplace. The ordinary preview task still works without the native database dependency.

**Checkpoint 02 — try it with your own model:** the [live AI demo](demo/README.md) serves a browser page from Rust. One Rig agent extracts quoted facts from pasted listings; another selects a cited answer from a small local guide. Start with **[setup for Inkling 2 Mini](demo/README.md#run-on-the-inkling-machine)**. The live path never substitutes the fictional checkpoint-01 results. The two crates have separate lockfiles so the original rules tests remain dependency-free.

**Checkpoint 01 — should this car get a visit?** A small, offline Rust library exercises the first pricing and routing rules from the [requirements](Car_Buying_Agent_Austria_Requirements_for_Steps_0_to_2.md). It is not yet a buyer-facing application. No network, model server, database, credentials, or seller data are needed to build, test, or run this checkpoint.

## Reproduce the checkpoint

Use a Rust toolchain supporting edition 2024, Cargo, and a working native linker. On Windows with the MSVC Rust target, install the Visual Studio C++ Build Tools and Windows SDK if the linker is missing. The formatting and lint checks also use rustfmt and Clippy.

| Purpose | Command from the repository root |
| --- | --- |
| Run all unit and snapshot tests | `cargo test --locked --offline --all-targets` |
| Run the three cases as a demo | `cargo run --locked --offline --example checkpoint` |
| Check formatting | `cargo fmt --all -- --check` |
| Check for warnings | `cargo clippy --locked --offline --all-targets -- -D warnings` |

In VS Code, **Tasks: Run Test Task** runs the same offline tests. [CI](.github/workflows/ci.yml) additionally runs the workbench suites (default and `saved-cars`) and the PDF draft tests on every push.

The [frozen inputs](fixtures/step1.rs) are **fictional**, written for these tests, not scraped or approved market evidence. The German text, prices, snapshot date, and peer IDs live together. The demo reads the hand-annotated inputs; it does not pretend to extract facts from prose.

| Synthetic listing | Comparable asking prices | Expected daily result |
| --- | ---: | --- |
| Golf, Wien | 5 | **Yes** — within the sample range. |
| Alfa 147, Graz | 3 | **Maybe** — too few comparables, even though its ask exceeds all three. No price position. |
| MX-5, Linz | 5 | **No** — above every comparable without an explanation in the listing. |

## What the tests establish

- **A-3 / D7:** a daily run cannot invoke the supplied mod-scoring node. A mod run invokes it once on the same listing. The five evidence-backed scores do not exist yet.
- **S1-3a / AT-3 (rule level):** zero to four peers cannot establish a price position. At five, the observed minimum and maximum are inclusive. These are **asking prices, not sale prices** (S1-3b). No Step 2 valuation is calculated.
- **S1-7 / A-4:** an evidenced walk-away or unexplained premium wins over missing information; otherwise, missing key facts or a small sample return *maybe*. Missing prices are not treated as zero. Rules use integer euro cents and are independent of sample order.

The [screening function](src/lib.rs) expects one price per distinct peer, excluding the subject. The buyer review applies the same rules through `screen_comparables` to a guide's published group size and middle-half range. It accepts explicit evidence signals; selecting live comparable tiers and cross-site deduplication are **not implemented**. Seller questions are now drafted separately in the [live demo](demo/src/seller.rs). The [snapshot tests](tests/checkpoint.rs) exercise the rules, not the full AT-1–AT-12 suite.

## Next checkpoint

Next: ingest the owner's forthcoming comparison data and show the matched rows, dates and exclusions. No new marketplace collection is planned. See the [roadmap](ROADMAP.md).
