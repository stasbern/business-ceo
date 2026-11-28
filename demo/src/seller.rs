//! German follow-ups for gaps in a validated extraction, not claims about the car.
use crate::ai::Fact;
use serde::Serialize;

#[derive(Serialize)]
pub struct SellerQuestion {
    field: &'static str,
    question_de: &'static str,
}

// Price, mileage and year matter for later comparisons. Use a fixed priority,
// not the order of the model's output. Do not send another prompt to draft these.
const TEMPLATES: &[(&str, &str)] = &[
    ("km", "Wie hoch ist der aktuelle Kilometerstand?"),
    ("price", "Wie hoch ist der aktuelle Angebotspreis in Euro?"),
    ("first_registration", "Wann war die Erstzulassung?"),
    ("make", "Von welcher Marke ist das Fahrzeug?"),
    ("model", "Um welches Modell handelt es sich genau?"),
    ("engine", "Welche Motorisierung hat das Fahrzeug?"),
    (
        "service_history",
        "Gibt es ein Serviceheft oder Rechnungen zu den letzten Services?",
    ),
    ("pickerl_until", "Bis wann ist das §57a-Pickerl gültig?"),
    ("accident_free", "Ist das Fahrzeug unfallfrei?"),
    ("version", "Um welche Ausstattungsvariante handelt es sich?"),
    (
        "location",
        "In welchem Ort kann ich das Fahrzeug besichtigen?",
    ),
    (
        "seller_type",
        "Verkaufen Sie das Fahrzeug privat oder gewerblich?",
    ),
];

pub fn draft(facts: &[Fact]) -> Vec<SellerQuestion> {
    TEMPLATES
        .iter()
        .filter(|(field, _)| facts.iter().any(|f| f.field == *field && f.quote.is_none()))
        .take(3)
        .map(|&(field, question_de)| SellerQuestion { field, question_de })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(field: &'static str, quote: Option<&str>) -> Fact {
        Fact {
            field,
            value: quote.map(str::to_owned),
            quote: quote.map(str::to_owned),
            label: if quote.is_some() {
                "sourced"
            } else {
                "unknown"
            },
        }
    }

    #[test]
    fn asks_only_about_unknowns_in_priority_order_up_to_three() {
        let facts = [
            fact("engine", None),
            fact("first_registration", None),
            fact("price", Some("6500 EUR")),
            fact("model", None),
            fact("km", None),
        ];
        let questions = draft(&facts);
        assert_eq!(
            questions.iter().map(|q| q.field).collect::<Vec<_>>(),
            ["km", "first_registration", "model"]
        );
        assert!(questions[0].question_de.contains("Kilometerstand"));
    }

    #[test]
    fn filling_a_gap_removes_its_question_and_complete_facts_need_no_draft() {
        let mut facts: Vec<_> = TEMPLATES
            .iter()
            .map(|(field, _)| fact(field, Some("quoted")))
            .collect();
        facts[0] = fact("km", None);
        assert_eq!(draft(&facts).len(), 1);
        facts[0] = fact("km", Some("123.000 km"));
        assert!(draft(&facts).is_empty());
    }
}
