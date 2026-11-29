use super::*;
use axum::{Json, Router, routing::post};

pub(crate) const GOLF: &str = "# Buying Guide: VW Golf Mk7 (2012–2020), Austria\n\nNov 28, 2026 · Test\n\n## At a glance\n| Fact | Value | Label |\n| --- | --- | --- |\n| Overlap years | 2012 can be a Mk6 | Verified |\n## Engines and versions\n**Rejected claim.** One site says the 1.4 TSI has a timing chain that stretches.\n## Market in Austria\n| First registered | Typical mileage | Under 100,000 km | 100,000–149,999 km | 150,000 km and more | All mileages |\n| --- | --- | --- | --- | --- | --- |\n| 2015–2016 | ~165,000 km | Too few (3) | €9,000–15,000 (€11,000), n=7 | €6,900–11,000 (€9,000), n=19 | €7,500–11,800 (€9,000), n=29 |\n\nSource: willhaben, saved 28 Nov 2026.\n## Known faults\n| System | Fault | Engines and years | Symptoms | Label | Sources |\n| --- | --- | --- | --- | --- | --- |\n| Cooling | Plastic thermostat module leaks coolant | 2.0 TDI | Coolant loss and residue | Verified | hh-autos |\n| Gearbox | Dry DSG clutch wear and judder | DQ200 | Judder when pulling away | Verified | ADAC |\n## Top-3 checks at a viewing\n1. **Coolant: look before the engine runs.**\n   - With the engine cold, the coolant level should sit between MIN and MAX.\n   - **Bad result:** residue or a wandering needle.\n## Walk away, deduct or ignore\n| Finding | Verdict | Cost to fix | Label |\n| --- | --- | --- | --- |\n| Coolant residue on a 2.0 TDI | Deduct | Up to €1,500 | Verified |\n";
const AUDI: &str = "# Buying Guide: Audi A4 B8 (2007–2015), Austria\n\nNov 28, 2026 · Test\n\n## Market in Austria\n| First registered | Asking price (p25–p75, median) |\n| --- | --- |\n| 2013 | €8,999–€13,990 (€10,500), n=15 |\n| 2014 | too few (n=3) |\n\nSource: willhaben, saved 28 Nov 2026.\n## Known faults\n| System | Fault | Engines and years | Symptoms | Label | Sources |\n| --- | --- | --- | --- | --- | --- |\n| Engine | Piston-ring oil consumption | 1.8 TFSI 2008–2011 | Blue smoke | Verified | ADAC |\n## Top-3 checks at a viewing\n1. **Oil: ask for the consumption test.**\n   - Ask for an oil-consumption test invoice.\n## Walk away, deduct or ignore\n| Finding | Verdict | Cost to fix | Label |\n| --- | --- | --- | --- |\n| Blue smoke on a 1.8 TFSI | Walk away | €3,000 | Verified |\n";

async fn embeddings(Json(body): Json<Value>) -> Json<Value> {
    // Topic axes stand in for semantics: German "Kühlmittel" lands next to English "coolant".
    let data: Vec<Value> = body["input"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let t = t.as_str().unwrap().to_lowercase();
            let axis = |words: &[&str]| f64::from(u8::from(words.iter().any(|w| t.contains(w))));
            json!({"object":"embedding","index":i,"embedding":[
                axis(&["coolant", "kühlmittel"]), axis(&["dsg", "getriebe", "gearbox"]), 0.05]})
        })
        .collect();
    Json(
        json!({"object":"list","model":"test-embed","data":data,"usage":{"prompt_tokens":1,"total_tokens":1}}),
    )
}
async fn encoder() -> Arc<Encoder> {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(l, Router::new().route("/v1/embeddings", post(embeddings)))
            .await
            .unwrap()
    });
    let provider = crate::ai::connect(&url, "llamacpp", "").unwrap();
    Arc::new(
        Encoder::new(
            &provider,
            "test-embed",
            "search_query: {text}".into(),
            "search_document: {title}: {text}".into(),
        )
        .unwrap(),
    )
}
pub(crate) fn mirror(dir: &Path) {
    std::fs::write(dir.join("Buying_Guide_Golf.md"), GOLF).unwrap();
    std::fs::write(dir.join("audi-a4-b8.md"), AUDI).unwrap();
    std::fs::write(dir.join("parts.csv"), PARTS).unwrap();
    std::fs::write(
        dir.join("RT-1-notes.md"),
        "# RT-1 project notes\nNot buyer knowledge.",
    )
    .unwrap();
}
pub(crate) const PARTS: &str = "\"model\",\"guide_id\",\"fault_or_job\",\"part\",\"oem_number\",\"oem_numbers_clean\",\"fits\",\"label\",\"fault_basis\",\"source_1_name\",\"source_1_url\",\"image_url\",\"image_status\",\"manual_link\"
\"VW Golf Mk7 (2012–2020)\",\"volkswagen-golf-7\",\"Oil service (1.6 / 2.0 TDI)\",\"Oil filter\",\"03N115562B\",\"03N115562B\",\"EA288 1.6 and 2.0 TDI\",\"Verified\",\"service item\",\"Cox Motor Parts\",\"https://parts.example/03n115562b\",\"https://img.example/03n.jpg\",\"direct_url_available\",\"https://manual.example/Volkswagen/2015/GTI/\"
\"VW Golf Mk7 (2012–2020)\",\"volkswagen-golf-7\",\"Leaking water pump (GTI, R)\",\"Water pump + thermostat housing\",\"06L121012A + 06L121111H\",\"06L121012A 06L121111H\",\"EA888 Gen3 1.8 and 2.0 TSI\",\"Verified\",\"guide fault table\",\"VAG Parts\",\"https://parts.example/06l121012a\",\"\",\"no_direct_image\",\"\"
\"Audi A4 B8 (2007–2015)\",\"audi-a4-b8\",\"Worn front control arms\",\"Upper arm straight left\",\"8K0407505A\",\"8K0407505A\",\"A4 B8\",\"Sourced\",\"guide fault table\",\"ECS Tuning\",\"https://parts.example/8k0407505a\",\"\",\"\",\"\"
";

#[tokio::test]
async fn guides_become_typed_rows_and_unchanged_files_keep_their_vectors() {
    let research = tempfile::tempdir().unwrap();
    let store = tempfile::tempdir().unwrap();
    mirror(research.path());
    let kb = Kb::open(&store.path().join("kb.db"), Some(encoder().await))
        .await
        .unwrap();
    let s = kb.sync(research.path()).await.unwrap();
    assert_eq!((s.guides, s.embedding.as_str()), (2, "pending"));
    assert!(s.problems.is_empty(), "{:?}", s.problems);
    assert_eq!(kb.embed_missing().await.unwrap(), s.chunks);

    let golf = kb.guide("vw-golf-mk7").await.unwrap().unwrap();
    assert_eq!(
        (
            golf.vehicle().as_str(),
            golf.covers(2016),
            golf.covers(2021)
        ),
        ("VW Golf Mk7", true, false)
    );
    assert!(kb.needs_mileage("vw-golf-mk7").await.unwrap());
    assert!(!kb.needs_mileage("audi-a4-b8").await.unwrap());
    let band = kb
        .price_band("vw-golf-mk7", 2016, Some(165_000))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((band.median_eur, band.n), (Some(9000), 19));
    assert!(
        kb.price_band("vw-golf-mk7", 2016, None)
            .await
            .unwrap()
            .is_none()
    );
    let audi = kb
        .price_band("audi-a4-b8", 2013, Some(250_000))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (audi.median_eur, audi.mileage_band.as_str()),
        (Some(10500), "All mileages")
    );
    let thin = kb
        .price_band("audi-a4-b8", 2014, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((thin.median_eur, thin.n), (None, 3));
    assert_eq!(
        kb.checks("vw-golf-mk7").await.unwrap()[0]
            .bad_result
            .as_deref(),
        Some("residue or a wandering needle.")
    );
    assert_eq!(kb.faults("vw-golf-mk7").await.unwrap().len(), 2);
    assert_eq!(
        kb.verdicts("audi-a4-b8").await.unwrap()[0].verdict,
        "Walk away"
    );
    let section = kb
        .section("vw-golf-mk7", "known-faults")
        .await
        .unwrap()
        .unwrap();
    assert!(section.lines.iter().any(|l| l.contains("thermostat")));

    // Editing one guide replaces only its rows; the other keeps its vectors.
    std::fs::write(
        research.path().join("audi-a4-b8.md"),
        AUDI.replace("€10,500", "€10,900"),
    )
    .unwrap();
    let s = kb.sync(research.path()).await.unwrap();
    assert!(s.embedded < s.chunks);
    // A partial index stays keyword-only: fused ranks would bury passages without a vector.
    assert!(!kb.vectors_ready());
    assert!(kb.search("Kühlmittel", None, 6).await.unwrap().is_empty());
    let redone = kb.embed_missing().await.unwrap();
    assert!(redone > 0 && redone < s.chunks, "{redone} of {}", s.chunks);
    assert!(kb.vectors_ready());
    assert!(!kb.search("Kühlmittel", None, 6).await.unwrap().is_empty());

    // Vectors from another embedding model do not count: search stays keyword-only until
    // they are replaced, instead of sending this model's queries at that model's index.
    kb.db
        .query("UPDATE chunk_vec SET model = 'old-model'; UPDATE kb_meta:embedding SET model = 'old-model';")
        .await
        .unwrap()
        .check()
        .unwrap();
    let s = kb.sync(research.path()).await.unwrap();
    assert_eq!((s.embedded, s.embedding.as_str()), (0, "pending"));
    assert!(!kb.vectors_ready());
    assert!(kb.search("Kühlmittel", None, 6).await.unwrap().is_empty());
    assert_eq!(
        kb.embed_missing().await.unwrap(),
        s.chunks,
        "every passage re-embedded"
    );
    assert!(kb.vectors_ready());
    assert!(!kb.search("Kühlmittel", None, 6).await.unwrap().is_empty());
    assert_eq!(
        kb.price_band("audi-a4-b8", 2013, None)
            .await
            .unwrap()
            .unwrap()
            .median_eur,
        Some(10900)
    );
    std::fs::remove_file(research.path().join("audi-a4-b8.md")).unwrap();
    let s = kb.sync(research.path()).await.unwrap();
    assert_eq!(s.guides, 1);
    assert!(kb.guide("audi-a4-b8").await.unwrap().is_none());
    assert_eq!(s.embedded, s.chunks);
}

#[tokio::test]
async fn hybrid_search_finds_german_questions_and_never_returns_rejected_claims() {
    let research = tempfile::tempdir().unwrap();
    let store = tempfile::tempdir().unwrap();
    mirror(research.path());
    let kb = Kb::open(&store.path().join("kb.db"), None).await.unwrap();
    kb.sync(research.path()).await.unwrap();
    let hits = kb
        .search("What leaks coolant on the 2.0 TDI?", Some("vw-golf-mk7"), 6)
        .await
        .unwrap();
    assert!(
        hits[0].source().starts_with("/research/vw-golf-mk7/"),
        "{}",
        hits[0].source()
    );
    assert!(hits.iter().any(|h| h.en.contains("thermostat")));
    assert!(
        kb.search("timing chain stretches", None, 6)
            .await
            .unwrap()
            .is_empty()
    );
    // Keyword search alone cannot bridge languages.
    assert!(
        kb.search("Kühlmittel", Some("vw-golf-mk7"), 6)
            .await
            .unwrap()
            .is_empty()
    );
    let kb = Kb::open(&store.path().join("embedded.db"), Some(encoder().await))
        .await
        .unwrap();
    kb.sync(research.path()).await.unwrap();
    kb.embed_missing().await.unwrap();
    let hits = kb
        .search("Kühlmittel", Some("vw-golf-mk7"), 3)
        .await
        .unwrap();
    assert!(
        hits.iter()
            .all(|h| h.source().starts_with("/research/vw-golf-mk7/"))
    );
    assert!(
        hits[0].en.to_lowercase().contains("coolant"),
        "{}",
        hits[0].en
    );
    assert!(
        kb.search("DSG Getriebe", Some("audi-a4-b8"), 3)
            .await
            .unwrap()
            .iter()
            .all(|h| h.source().contains("audi-a4-b8"))
    );
}

#[tokio::test]
async fn parts_rows_link_to_guides_and_keep_their_keys_across_unrelated_edits() {
    let (research, store) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    mirror(research.path());
    let kb = Kb::open(&store.path().join("kb.db"), None).await.unwrap();
    let s = kb.sync(research.path()).await.unwrap();
    assert_eq!(s.parts, 3);
    let golf = kb.parts("vw-golf-mk7").await.unwrap();
    assert_eq!(golf.len(), 2);
    assert_eq!(golf[0].oem_numbers, ["03N115562B"]);
    assert_eq!(golf[0].sources[0].url, "https://parts.example/03n115562b");
    assert_eq!(
        golf[0].image_url.as_deref(),
        Some("https://img.example/03n.jpg")
    );
    assert!(golf[1].image_url.is_none());
    let first = golf[0].key.clone();
    let edited = PARTS.replace("8K0407505A\",\"8K0407505A", "8K0407505N\",\"8K0407505N");
    std::fs::write(research.path().join("parts.csv"), edited).unwrap();
    kb.sync(research.path()).await.unwrap();
    assert_eq!(kb.parts("vw-golf-mk7").await.unwrap()[0].key, first);
    assert_eq!(
        kb.parts("audi-a4-b8").await.unwrap()[0].oem_numbers,
        ["8K0407505N"]
    );
    std::fs::remove_file(research.path().join("parts.csv")).unwrap();
    assert_eq!(kb.sync(research.path()).await.unwrap().parts, 0);
}

#[tokio::test]
async fn a_saved_car_keeps_its_review_and_facts_and_one_posting_stays_one_car() {
    let (research, store) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    mirror(research.path());
    let kb = Kb::open(&store.path().join("kb.db"), None).await.unwrap();
    kb.sync(research.path()).await.unwrap();
    let review = json!({
        "sample": false, "listing": "VW Golf VII, 167000 km", "reader": "model",
        "posting": {"url": "https://www.willhaben.at/iad/gebrauchtwagen/d/auto/x-1/", "method": "direct HTTPS",
            "read_at": "2026-11-29T10:00:00Z", "published": "2026-11-20"},
        "facts": [{"field": "km", "value": "167000", "quote": "167000 km", "label": "sourced"},
                  {"field": "vin", "value": null, "quote": null, "label": "unknown"}],
        "title": "VW Golf Mk7", "car": "VW Golf VII", "guide": "vw-golf-mk7", "match_reason": "Golf VII",
        "year": 2016, "km": 167000, "ask_cents": 975000, "difference_cents": 75000,
        "market": {"median": 9000, "low": 6900, "high": null, "date": "2026-11-28"},
        "price_note": "note", "next": "next", "checks": [{"title": "Coolant", "bad_result": null}],
        "applies": [], "applies_note": null, "seller_message": "Guten Tag!",
    });
    let key = kb.save_car(&review, Some("1")).await.unwrap();
    let car = kb.car(&key).await.unwrap().unwrap();
    assert_eq!(car.car["guide_key"], "vw-golf-mk7");
    assert_eq!(car.car["market"]["median"], 9000);
    assert_eq!(car.car["checks"][0]["title"], "Coolant");
    assert_eq!(car.facts.len(), 2);
    assert_eq!(car.facts[0]["value"], "167000");
    let part = kb.parts("vw-golf-mk7").await.unwrap()[0].key.clone();
    kb.set_car_parts(&key, &[(part, "2.0 TDI".into())], "test")
        .await
        .unwrap();
    kb.add_part_answer(&key, "oil filter", json!({"candidates": []}), "test")
        .await
        .unwrap();

    let mut again = review.clone();
    again["ask_cents"] = json!(900000);
    again["facts"] =
        json!([{"field": "km", "value": "168000", "quote": "168000 km", "label": "sourced"}]);
    kb.set_buyer_fact(&key, "vin", Some("WVWZZZAUZGW123456"))
        .await
        .unwrap();
    assert_eq!(kb.save_car(&again, Some("1")).await.unwrap(), key);
    let car = kb.car(&key).await.unwrap().unwrap();
    assert_eq!(
        (car.car["ask_cents"].as_i64(), car.facts.len()),
        (Some(900000), 2)
    );
    assert!(
        car.facts
            .iter()
            .any(|f| f["label"] == "buyer" && f["value"] == "WVWZZZAUZGW123456"),
        "what the buyer entered survives saving the posting again"
    );
    kb.set_buyer_fact(&key, "vin", None).await.unwrap();
    assert_eq!(kb.car(&key).await.unwrap().unwrap().facts.len(), 1);
    assert_eq!(car.parts[0]["row"]["part"], "Oil filter");
    assert_eq!(car.answers[0]["question"], "oil filter");
    let other = kb.save_car(&review, None).await.unwrap();
    assert_ne!(other, key);
    assert_eq!(kb.cars().await.unwrap().len(), 2);

    // Re-importing research leaves saved cars and their part links alone.
    std::fs::write(
        research.path().join("Buying_Guide_Golf.md"),
        GOLF.replace("€9,000)", "€9,100)"),
    )
    .unwrap();
    kb.sync(research.path()).await.unwrap();
    assert_eq!(kb.car(&key).await.unwrap().unwrap().parts.len(), 1);

    assert!(kb.delete_car(&key).await.unwrap());
    assert!(kb.car(&key).await.unwrap().is_none());
    assert!(!kb.delete_car(&key).await.unwrap());
}

#[tokio::test]
async fn repository_research_loads_cleanly() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/research");
    if !dir
        .join("Buying_Guide_VW_Golf_Mk7_20122020_Austria.md")
        .is_file()
    {
        return;
    }
    let store = tempfile::tempdir().unwrap();
    let kb = Kb::open(&store.path().join("kb.db"), None).await.unwrap();
    let s = kb.sync(&dir).await.unwrap();
    assert!(s.problems.is_empty(), "{:#?}", s.problems);
    assert_eq!(s.guides, 14);
    if dir.join("parts_with_image_links.csv").is_file() {
        assert!(s.parts > 100, "{}", s.parts);
        assert!(!kb.parts("vw-golf-mk7").await.unwrap().is_empty());
        assert!(!kb.parts("bmw-3er-e90").await.unwrap().is_empty());
    }
    let facelift = kb
        .price_band("vw-golf-mk7", 2018, Some(160_000))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(facelift.group_label, "2017–2019 (facelift)");
    let band = kb
        .price_band("vw-golf-mk7", 2016, Some(165_000))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (band.low_eur, band.median_eur, band.high_eur, band.n),
        (Some(6900), Some(9000), Some(11000), 19)
    );
    for g in kb
        .guides()
        .await
        .unwrap()
        .iter()
        .filter(|g| g.kind == "generation")
    {
        assert_eq!(kb.checks(&g.id).await.unwrap().len(), 3, "{}", g.id);
        assert!(!kb.faults(&g.id).await.unwrap().is_empty(), "{}", g.id);
    }
    assert!(
        !kb.search(
            "replacement part number VIN",
            Some("oem-part-lookup-playbook"),
            3
        )
        .await
        .unwrap()
        .is_empty()
    );
}
