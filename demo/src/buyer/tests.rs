use super::*;
use crate::kb::tests::mirror;

async fn buyer(research: &std::path::Path, store: &std::path::Path) -> Arc<Buyer> {
    let kb = Kb::open(&store.join("kb.db"), None).await.unwrap();
    kb.sync(research).await.unwrap();
    Arc::new(Buyer {
        kb: Arc::new(kb),
        agents: None,
        postings: posting::Importer::new(),
        blank: blank::Blank::default(),
        recent: Mutex::default(),
        manuals: crate::manual::Site::configured(),
        vision: None,
    })
}
async fn review_json(b: &Arc<Buyer>, input: Input) -> Result<Value, Failure> {
    review(State(b.clone()), Json(input))
        .await
        .map(|Json(r)| json!(r))
}

#[tokio::test]
async fn the_example_is_priced_and_checked_from_the_knowledge_base_without_a_model() {
    let (research, store) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    mirror(research.path());
    let b = buyer(research.path(), store.path()).await;
    let v = review_json(&b, Input::Sample).await.unwrap();
    assert_eq!(v["guide"], "vw-golf-mk7");
    assert_eq!(v["title"], "VW Golf Mk7");
    assert_eq!(
        (
            v["year"].as_i64(),
            v["km"].as_i64(),
            v["ask_cents"].as_i64()
        ),
        (Some(2016), Some(165000), Some(950000))
    );
    assert_eq!(v["market"]["median"], 9000);
    assert_eq!(v["market"]["n"], 19);
    assert_eq!(v["difference_cents"], 50000);
    assert_eq!(v["market"]["basis"], "year_and_mileage");
    assert!(
        v["market"]["source"]
            .as_str()
            .unwrap()
            .starts_with("/research/vw-golf-mk7/market-in-austria#L")
    );
    assert_eq!(
        v["next"],
        "The price fits the guide’s range. Ask for the records before travelling."
    );
    assert_eq!(
        v["checks"][0]["title"],
        "Coolant: look before the engine runs"
    );
    assert_eq!(
        v["checks"][0]["bad_result"],
        "residue or a wandering needle."
    );
    assert!(v["applies"].as_array().unwrap().is_empty());
    assert!(v["applies_note"].as_str().unwrap().contains("chat model"));
    assert_eq!(v["facts"].as_array().unwrap().len(), 9);
    assert_eq!(v["focus"], "viewing");
}

#[tokio::test]
async fn a_submitted_posting_without_the_model_is_refused_not_guessed() {
    let (research, store) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    mirror(research.path());
    let b = buyer(research.path(), store.path()).await;
    let err = review_json(
        &b,
        Input::Listing {
            text: "VW Golf VII 2.0 TDI, Erstzulassung 2016, 165.000 km, 9.500 EUR".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(err.0, StatusCode::SERVICE_UNAVAILABLE);
    assert!(err.1.0["error"].as_str().unwrap().contains("BASE_MODEL"));
    let mut h = HeaderMap::new();
    h.insert(
        "x-posting-url",
        "https://www.willhaben.at/iad/gebrauchtwagen/d/auto/fixture-9000000000000001/"
            .parse()
            .unwrap(),
    );
    let html = include_bytes!("../../tests/fixtures/willhaben-synthetic.html");
    let err = posting_copy(State(b.clone()), h, Bytes::from_static(html))
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!(err.0, StatusCode::SERVICE_UNAVAILABLE);
    let err = review_json(
        &b,
        Input::Listing {
            text: "https://example.at/x".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(err.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn citations_open_the_stored_section_at_the_cited_line() {
    let (research, store) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    mirror(research.path());
    let b = buyer(research.path(), store.path()).await;
    let v = review_json(&b, Input::Sample).await.unwrap();
    let src = v["checks"][0]["source"].as_str().unwrap();
    let (loc, line) = src
        .trim_start_matches("/research/")
        .split_once("#L")
        .unwrap();
    let (doc, key) = loc.split_once('/').unwrap();
    let Html(html) = passage(State(b.clone()), Path((doc.into(), key.into())))
        .await
        .unwrap();
    assert!(html.contains(&format!("id='L{line}'")));
    assert!(html.contains("Coolant: look before the engine runs"));
    assert!(
        passage(
            State(b),
            Path(("not-a-guide".into(), "known-faults".into()))
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn without_a_model_a_tip_is_the_top_research_excerpt() {
    let (research, store) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    mirror(research.path());
    let b = buyer(research.path(), store.path()).await;
    let Json(t) = tip(
        State(b.clone()),
        Json(Tip {
            topic: Topic::Viewing,
            guide: Some("vw-golf-mk7".into()),
            car: Some("VW Golf VII 2.0 TDI coolant".into()),
        }),
    )
    .await
    .unwrap();
    assert!(
        t["source"]
            .as_str()
            .unwrap()
            .starts_with("/research/vw-golf-mk7/")
    );
    assert_eq!(t["method"], "Research excerpt · no AI connected");
    let Json(t) = tip(
        State(b),
        Json(Tip {
            topic: Topic::Viewing,
            guide: Some("audi-a4-b7".into()),
            car: None,
        }),
    )
    .await
    .unwrap();
    assert!(t["quote"].is_null());
}

#[test]
fn car_facts_reach_the_model_as_values_and_lists_as_arrays() {
    let mut facts = sample_facts();
    for item in ["Zahnriemen neu", "Bremsen neu"] {
        facts.push(Fact {
            field: "recent_work",
            value: Some(item.into()),
            quote: Some(item.into()),
            label: "sourced",
        });
    }
    let car = car_json(sourced(&facts));
    assert_eq!(car["km"], "165000");
    assert_eq!(car["recent_work"], json!(["Zahnriemen neu", "Bremsen neu"]));
    assert!(same_make("VW", "Volkswagen") && !same_make("VW", "Audi"));
}
