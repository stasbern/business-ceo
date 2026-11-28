use super::*;

#[tokio::test]
async fn annual_guides_never_invent_joint_tiers_or_borrow_another_models_checks() {
    let d = tempfile::tempdir().unwrap();
    mirror(d.path());
    let example = "# Buying Guide: Audi A4 B7 (2004–2009), Austria\n## Market in Austria\n| Mileage band | Asking price (p25–p75, median) |\n| All mileages | €1–99 (€10), n=75 |\n\n| First registered | Asking price (p25–p75, median) |\n| --- | --- |\n| 2006 | €2,000–€6,000 (€3,450), n=12 |\n| 2007 | too few (n=3) |\n\nSource: test snapshot, saved 28 Nov 2026.\n## Top-3 checks at a viewing\n1. **Look at the records.**\n   - Ask to see the last inspection report for this Audi.\n   - **Bad result:** Do not promote this marker.\n";
    std::fs::write(d.path().join("audi-a4-b7.md"), example).unwrap();
    let b = app(d.path()).await;
    for (name, year, expected) in [
        ("Audi A4 B7", 2006, Some(3450)),
        ("Audi A4 B7", 2007, None),
        ("Audi A4 B7", 2016, None),
        ("Audi A4", 2006, None),
        ("Audi A4 B7 and Audi A4 B8", 2006, None),
        ("Audi A6 C8 e-tron", 2024, None),
    ] {
        let Json(r) = review(
            State(b.clone()),
            Json(Input::Listing {
                text: format!("{name}, EZ {year}, 160000 km, €4500"),
            }),
        )
        .await
        .unwrap();
        assert_eq!(r["market"]["median"].as_i64(), expected, "{name} / {year}");
        assert!(r["cooling_limit"].is_null());
        if expected.is_some() {
            assert_eq!(r["market"]["basis"], "registration_year");
            assert_eq!(r["focus"], "viewing");
            assert!(
                r["checks"][0]["source"]
                    .as_str()
                    .unwrap()
                    .starts_with("/research/audi-a4-b7/")
            );
        } else if year != 2007 {
            assert!(r["market"].is_null());
        }
    }
    let Json(t) = tip(
        State(b.clone()),
        Json(Tip {
            focus: Focus::Viewing,
            guide: Some("audi-a4-b7".into()),
        }),
    )
    .await
    .unwrap();
    assert!(
        t["source"]
            .as_str()
            .unwrap()
            .starts_with("/research/audi-a4-b7/")
    );
    assert!(!t.to_string().contains("promote"));
    let Json(t) = tip(
        State(b),
        Json(Tip {
            focus: Focus::Viewing,
            guide: Some("audi-a6-c8".into()),
        }),
    )
    .await
    .unwrap();
    assert!(t["quote"].is_null());
}

const GUIDE: &str = "# Buying Guide: VW Golf Mk7\n\nNov 28, 2026 · Test\n\n## Market in Austria\n| First registered | Typical mileage | Under 100,000 km | 100,000–149,999 km | 150,000 km and more | All mileages |\n| --- | --- | --- | --- | --- | --- |\n| 2015–2016 | 165,000 km | Too few (3) | €8,000–12,000 (€10,000), n=7 | €6,800–10,650 (€8,750), n=19 | €1–99,999 (€7,000), n=29 |\nSource: saved 28 Nov 2026.\n## Known faults\n| Cooling | Plastic thermostat module leaks | 2.0 TDI | Dried coolant residue | Sourced | Test |\n| Body | Water gets in through a drain | All | Damp carpet | Sourced | Test |\n## Top-3 checks at a viewing\n   - With the engine cold, check the coolant level.\n   - Read the last §57a inspection report for noted wear.\n## Walk away, deduct or ignore\n| Coolant residue or low coolant on a 2.0 TDI, no invoice for the thermostat module | Deduct | Up to €1,275 in this fixture | Sourced |\n## Rejected claim\nNever recommend a timing chain on this basis.\n";
const PLAYBOOK: &str = "# OEM playbook\n## Inputs\n- Vehicle: make, model, generation and registration.\n- Target part: identify its location.\n## Step 5 — VIN-exact confirmation\n- Cross-check equipment codes before confirming a part number.\n## Guardrails\nDo not treat this as fitment data.\n";
pub(crate) fn mirror(dir: &std::path::Path) {
    std::fs::write(
        dir.join("Buying_Guide_VW_Golf_Mk7_20122020_Austria.md"),
        GUIDE,
    )
    .unwrap();
    std::fs::write(dir.join("oem-part-lookup-playbook.md"), PLAYBOOK).unwrap();
}
async fn app(dir: &std::path::Path) -> Arc<Buyer> {
    Arc::new(Buyer {
        research: Research::load(dir, &Guide::new(None).await.unwrap()),
        agents: None,
        postings: posting::Importer::new(""),
        blank: blank::Blank::default(),
    })
}
#[test]
fn listing_values_are_anchored_to_their_units_and_first_registration() {
    let i = identify(SAMPLE);
    assert!(i.mk7);
    assert_eq!(
        (i.year, i.km, i.ask),
        (Some(2016), Some(165000), Some(950000))
    );
    for (s, ask) in [
        ("€ 9.500,50", 950050),
        ("Preis: EUR 9,500", 950000),
        ("9500 EUR", 950000),
    ] {
        assert_eq!(identify(s).ask, Some(ask), "{s}");
    }
    assert!(
        identify("VW Golf VII Baujahr 2016, 165000 km")
            .year
            .is_none()
    );
    assert!(identify("9000 EUR oder 7000 EUR").ask.is_none());
    assert!(
        identify("VW Golf VII, Leasing 199 EUR monatlich")
            .ask
            .is_none()
    );
    assert_eq!(
        identify("VW Golf VII, DQ200, Schaltgetriebe").focus,
        Focus::Body
    );
    assert!(!identify("VW Golf VII Cabrio").mk7);
    assert!(!identify("VW Golf VIII 2018").mk7);
}

#[tokio::test]
async fn automatic_report_reads_the_mirrored_cell_and_never_uses_an_all_mileage_average() {
    let d = tempfile::tempdir().unwrap();
    mirror(d.path());
    let b = app(d.path()).await;
    let Json(v) = review(State(b.clone()), Json(Input::Sample)).await.unwrap();
    assert_eq!(v["market"]["median"], 8750);
    assert_eq!(v["difference_cents"], 75000);
    assert_eq!(v["market"]["n"], 19);
    assert_eq!(v["checks"].as_array().unwrap().len(), 3);
    assert!(
        v["cooling_limit"]["estimate"]
            .as_str()
            .unwrap()
            .contains("1,275")
    );
    assert!(v["market"]["source"].as_str().unwrap().contains("#L"));
    for (km, median) in [
        (99_999, None),
        (100_000, Some(10000)),
        (149_999, Some(10000)),
        (150_000, Some(8750)),
    ] {
        assert_eq!(b.research.market(2016, km).unwrap().median, median);
    }
    let Json(v) = review(
        State(b.clone()),
        Json(Input::Listing {
            text: SAMPLE.replace("165.000 km", "80.000 km"),
        }),
    )
    .await
    .unwrap();
    assert!(v["difference_cents"].is_null());
    assert!(v["market"]["median"].is_null());
    assert_eq!(v["market"]["n"], 3);
    let Json(v) = review(
        State(b),
        Json(Input::Listing {
            text: SAMPLE.replace("Golf VII", "Golf VI"),
        }),
    )
    .await
    .unwrap();
    assert!(v["market"].is_null());
    assert_eq!(v["checks"], json!([]));
}

#[tokio::test]
async fn retrieval_uses_only_the_right_document_and_links_the_actual_section() {
    let d = tempfile::tempdir().unwrap();
    mirror(d.path());
    let b = app(d.path()).await;
    for (f, path) in [
        (Focus::Cooling, "/research/golf/"),
        (Focus::Parts, "/research/parts/"),
    ] {
        let Json(v) = tip(
            State(b.clone()),
            Json(Tip {
                focus: f,
                guide: None,
            }),
        )
        .await
        .unwrap();
        let src = v["source"].as_str().unwrap();
        assert!(src.starts_with(path));
        let (loc, line) = src
            .trim_start_matches("/research/")
            .split_once("#L")
            .unwrap();
        let (doc, key) = loc.split_once('/').unwrap();
        let Html(html) = passage(State(b.clone()), Path((doc.into(), key.into())))
            .await
            .unwrap();
        assert!(html.contains(&format!("id='L{line}'")));
        assert!(!v.to_string().contains("Rejected claim"));
    }
    assert!(
        passage(State(b), Path(("not-allowed".into(), "inputs".into())))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn missing_research_is_not_a_crash_or_a_fake_price() {
    let d = tempfile::tempdir().unwrap();
    let b = app(d.path()).await;
    let Json(v) = review(State(b.clone()), Json(Input::Sample)).await.unwrap();
    assert!(v["market"].is_null());
    assert_eq!(v["checks"], json!([]));
    assert_eq!(v["parts"], false);
    let err = review(
        State(b),
        Json(Input::Listing {
            text: "https://example.at/listing".into(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(err.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn changed_guide_date_and_rejected_cost_are_not_silently_trusted() {
    let d = tempfile::tempdir().unwrap();
    mirror(d.path());
    std::fs::write(
        d.path()
            .join("Buying_Guide_VW_Golf_Mk7_20122020_Austria.md"),
        GUIDE
            .replace("saved 28 Nov 2026", "saved 2 Jan 2020")
            .replace(
                "€1,275 in this fixture | Sourced",
                "€1,275 in this fixture | Rejected",
            ),
    )
    .unwrap();
    let Json(v) = review(State(app(d.path()).await), Json(Input::Sample))
        .await
        .unwrap();
    assert_eq!(v["market"]["date"], "2020-01-02");
    assert_eq!(v["market"]["stale"], true);
    assert!(v["cooling_limit"].is_null());
}

#[tokio::test]
async fn blocked_link_paste_and_saved_copy_use_same_review_without_fixture_leakage() {
    let d = tempfile::tempdir().unwrap();
    mirror(d.path());
    let b = app(d.path()).await;
    let url = "https://www.willhaben.at/iad/gebrauchtwagen/d/auto/fixture-9000000000000001/";
    let denied = review(State(b.clone()), Json(Input::Link { url: url.into() }))
        .await
        .unwrap_err();
    assert_eq!(denied.0, StatusCode::FORBIDDEN);
    assert!(
        denied.1.0["error"]
            .as_str()
            .unwrap()
            .contains("No marketplace request")
    );
    let Json(p) = review(
        State(b.clone()),
        Json(Input::PastedPosting {
            url: format!("{url}?tracking=1"),
            text: SAMPLE.replace("9.500", "8.500"),
        }),
    )
    .await
    .unwrap();
    assert_eq!(p["posting"]["url"], url);
    assert_eq!(p["ask_cents"], 850000);
    assert_eq!(p["sample"], false);
    assert!(p["posting"]["fields"].is_null());
    let mut h = HeaderMap::new();
    h.insert("x-posting-url", url.parse().unwrap());
    let html = include_str!("../../tests/fixtures/willhaben-synthetic.html").replace(
        "\"verticalId\":3",
        "\"verticalId\":3,\"publishedDate\":\"2019-01-01\"",
    );
    let Json(c) = posting_copy(State(b.clone()), h.clone(), Bytes::from(html.clone()))
        .await
        .unwrap();
    assert_eq!(c["year"], 2016);
    assert_eq!(c["km"], 167000);
    assert_eq!(c["ask_cents"], 975000);
    assert_eq!(c["difference_cents"], 100000);
    assert_eq!(c["posting"]["possibly_stale"], true);
    assert!(!c.to_string().contains("not-a-phone"));
    let Json(c) = posting_copy(
        State(b.clone()),
        h.clone(),
        Bytes::from(html.replace("€ 9.750", "299 EUR pro Monat")),
    )
    .await
    .unwrap();
    assert!(c["ask_cents"].is_null());
    assert!(c["difference_cents"].is_null());
    assert!(
        posting_copy(State(b), h, Bytes::from("<p>unavailable</p>"))
            .await
            .is_err()
    );
}
