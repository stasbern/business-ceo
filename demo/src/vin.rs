//! Position decode of a 17-character VIN (FIN): maker by the world manufacturer code and the
//! model year by position 10. Maker-specific codes (VAG platform, plant) are passed on as written.
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Decoded {
    pub vin: String,
    pub wmi: String,
    pub maker: Option<&'static str>,
    /// Positions 7–8; on VW-group cars the platform, e.g. AU = Golf Mk7.
    pub platform: String,
    pub model_year: Option<i64>,
    pub plant: String,
}

const MAKERS: [(&str, &str); 26] = [
    ("WVW", "Volkswagen"),
    ("WV1", "Volkswagen Commercial Vehicles"),
    ("WV2", "Volkswagen Commercial Vehicles"),
    ("WAU", "Audi"),
    ("WUA", "Audi Sport"),
    ("TRU", "Audi (Győr)"),
    ("WBA", "BMW"),
    ("WBS", "BMW M"),
    ("WBY", "BMW i"),
    ("TMB", "Škoda"),
    ("VSS", "SEAT / Cupra"),
    ("WDD", "Mercedes-Benz"),
    ("WDB", "Mercedes-Benz"),
    ("W1K", "Mercedes-Benz"),
    ("WF0", "Ford (Germany)"),
    ("W0L", "Opel"),
    ("VF1", "Renault"),
    ("VF3", "Peugeot"),
    ("VF7", "Citroën"),
    ("ZFA", "Fiat"),
    ("JMZ", "Mazda"),
    ("JTD", "Toyota"),
    ("KNA", "Kia"),
    ("KMH", "Hyundai"),
    ("YV1", "Volvo"),
    ("WP0", "Porsche"),
];
const YEARS: &str = "ABCDEFGHJKLMNPRSTVWXY123456789";

/// Upper-case VIN without spaces or dashes, if it has the 17-character VIN form.
pub fn normalize(raw: &str) -> Option<String> {
    let v: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_uppercase();
    (v.len() == 17
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() && !matches!(c, 'I' | 'O' | 'Q')))
    .then_some(v)
}

/// Position 10 repeats every 30 years; the cycle closest to the registration year wins,
/// otherwise the latest year not after next year.
pub fn decode(vin: &str, registered: Option<i64>, this_year: i64) -> Option<Decoded> {
    let vin = normalize(vin)?;
    let code = vin.chars().nth(9)?;
    let model_year = YEARS.find(code).map(|i| {
        let (old, new) = (1980 + i as i64, 2010 + i as i64);
        match registered {
            Some(r) if (old - r).abs() < (new - r).abs() => old,
            Some(_) => new,
            None if new <= this_year + 1 => new,
            None => old,
        }
    });
    let wmi = vin[..3].to_owned();
    Some(Decoded {
        maker: MAKERS.iter().find(|(w, _)| *w == wmi).map(|(_, m)| *m),
        wmi,
        platform: vin[6..8].to_owned(),
        model_year,
        plant: vin[10..11].to_owned(),
        vin,
    })
}

/// What the buyer page shows: the VIN, who supplied it (`posting` or `buyer`) and its decode.
pub fn view(vin: &str, source: &str, registered: Option<i64>) -> serde_json::Value {
    let this_year = chrono::Datelike::year(&chrono::Utc::now().date_naive()) as i64;
    serde_json::json!({"value": vin, "source": source, "decoded": decode(vin, registered, this_year)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_golf_vin_names_maker_platform_and_model_year() {
        let d = decode("wvw zzz au zgw 123456", Some(2016), 2026).unwrap();
        assert_eq!(d.vin, "WVWZZZAUZGW123456");
        assert_eq!(d.maker, Some("Volkswagen"));
        assert_eq!(d.platform, "AU");
        assert_eq!(d.model_year, Some(2016));
        assert_eq!(d.plant, "W");
        assert_eq!(
            decode("WAUZZZ8K0AA000001", None, 2026).unwrap().model_year,
            Some(2010)
        );
        assert_eq!(
            decode("WAUZZZ8K0AA000001", Some(1992), 2026)
                .unwrap()
                .model_year,
            Some(1980)
        );
        assert!(normalize("WVWZZZAUZGW12345").is_none(), "16 characters");
        assert!(normalize("WVWZZZAUZGO123456").is_none(), "O is never used");
    }
}
