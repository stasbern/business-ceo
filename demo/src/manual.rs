//! Workshop-manual pages from LEMON Manuals (and Operation CHARM, which it mirrors), read on
//! demand for one buyer's repair question: the manual's "all links on one page" index once,
//! then the few procedure pages the chat model picks. One request at a time, at least a second
//! apart, cached by the caller; never the /bundle/ downloads, which robots.txt disallows.
use anyhow::{Context, Result, ensure};
use regex::Regex;
use scraper::{ElementRef, Html, Node, Selector};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use url::Url;

const HOSTS: [&str; 2] = ["lemon-manuals.org.ua", "charm.li"];
const INDEX_PAGE: &str = "Repair%20and%20Diagnosis%20%28Single%20Page%29/";
const MAX_INDEX: usize = 24 * 1024 * 1024;
const MAX_PAGE: usize = 3 * 1024 * 1024;
const MAX_BLOCKS: usize = 250;
const GAP: Duration = Duration::from_millis(1200);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub url: String,
}
#[derive(Clone, Debug)]
pub struct Index {
    /// The manual's vehicle, e.g. "2015 Volkswagen GTI Autobahn, 2.0L Eng VIN 4, Automatic DCT Trans".
    pub title: String,
    pub entries: Vec<Entry>,
}
/// (manual vehicle, relative procedure links) as read from the site, for the caller to cache.
pub type Toc = (String, Vec<String>);
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Block {
    Text { text: String },
    Image { src: String, alt: String },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub blocks: Vec<Block>,
    pub courtesy: Option<String>,
}

pub struct Site {
    hosts: Vec<String>,
    client: reqwest::Client,
    last: Mutex<Option<Instant>>,
    indexes: std::sync::Mutex<HashMap<String, Arc<Index>>>,
    /// Tests serve a manual host from a local plain-HTTP server.
    #[cfg(test)]
    pub local: Option<(String, String)>,
}

impl Site {
    pub fn configured() -> Self {
        Self::with_hosts(HOSTS.iter().map(|h| (*h).to_owned()).collect())
    }
    fn with_hosts(hosts: Vec<String>) -> Self {
        let allowed = hosts.clone();
        let client = reqwest::Client::builder()
            .https_only(!cfg!(test))
            .redirect(reqwest::redirect::Policy::custom(move |a| {
                let ok = a
                    .url()
                    .host_str()
                    .is_some_and(|h| allowed.iter().any(|x| x == h))
                    && !a.url().path().starts_with("/bundle/");
                if a.previous().len() < 3 && ok {
                    a.follow()
                } else {
                    a.stop()
                }
            }))
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(120))
            .user_agent("CarBuyingAgentAT/0.2 (one buyer's on-demand repair lookup)")
            .build()
            .expect("static HTTP client configuration");
        Self {
            hosts,
            client,
            last: Mutex::new(None),
            indexes: std::sync::Mutex::default(),
            #[cfg(test)]
            local: None,
        }
    }
    #[cfg(test)]
    pub fn for_test(host: &str, local: &str) -> Self {
        let mut s = Self::with_hosts(vec![host.to_owned()]);
        s.local = Some((
            format!("https://{host}"),
            local.trim_end_matches('/').to_owned(),
        ));
        s
    }

    /// A manual's model page ("…/Volkswagen/2015/GTI …/"), if it is on a supported site.
    pub fn base(&self, url: &str) -> Option<Url> {
        let u = Url::parse(url).ok()?;
        (u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| self.hosts.iter().any(|x| x == h))
            && u.username().is_empty()
            && u.query().is_none()
            && u.path().ends_with('/')
            && u.path().matches('/').count() >= 4
            && !u.path().starts_with("/bundle/"))
        .then_some(u)
    }
    fn allowed(&self, u: &Url) -> bool {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| self.hosts.iter().any(|x| x == h))
            && !u.path().starts_with("/bundle/")
    }

    async fn get(&self, url: &Url, max: usize) -> Result<String> {
        ensure!(self.allowed(url), "not a supported manual page: {url}");
        #[allow(unused_mut)]
        let mut target = url.to_string();
        #[cfg(test)]
        if let Some((from, to)) = &self.local {
            target = target.replacen(from.as_str(), to, 1);
        }
        // Held across the request: one request at a time, spaced out.
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep(GAP.saturating_sub(t.elapsed())).await;
        }
        let sent = self
            .client
            .get(&target)
            .header("Accept", "text/html")
            .send()
            .await;
        *last = Some(Instant::now());
        let mut r = sent.context("the manual site did not answer")?;
        ensure!(
            r.status().is_success(),
            "the manual site answered HTTP {}",
            r.status()
        );
        let mut body = Vec::new();
        while let Some(chunk) = r.chunk().await.context("the manual page was cut off")? {
            ensure!(
                body.len() + chunk.len() <= max,
                "the manual page is larger than expected"
            );
            body.extend_from_slice(&chunk);
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }

    /// The full table of contents; `cached` holds an earlier read. A fresh read is returned for caching.
    pub async fn index(
        &self,
        base: &Url,
        cached: Option<Toc>,
    ) -> Result<(Arc<Index>, Option<Toc>)> {
        let page = base.join(INDEX_PAGE)?;
        if let Some(i) = self.indexes.lock().unwrap().get(page.as_str()) {
            return Ok((i.clone(), None));
        }
        let (index, fresh) = match cached {
            Some((title, hrefs)) => (from_hrefs(title, &hrefs, &page), None),
            None => {
                let html = self.get(&page, MAX_INDEX).await?;
                let (title, hrefs) = parse_index(&html)?;
                (
                    from_hrefs(title.clone(), &hrefs, &page),
                    Some((title, hrefs)),
                )
            }
        };
        let index = Arc::new(index);
        let mut memo = self.indexes.lock().unwrap();
        if memo.len() >= 4 {
            memo.clear();
        }
        memo.insert(page.to_string(), index.clone());
        Ok((index, fresh))
    }

    pub async fn page(&self, url: &str) -> Result<Page> {
        let u = Url::parse(url)?;
        let html = self.get(&u, MAX_PAGE).await?;
        parse_page(&html, &u)
    }
}

fn decode(segment: &str) -> String {
    let b = segment.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// (manual vehicle, relative procedure links) from the single-page table of contents.
pub fn parse_index(html: &str) -> Result<Toc> {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"<title>[^<]*?— ([^<]+?)(?: Service Manual)?(?: ~[^<]*)?</title>").unwrap()
    });
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r##"<a href="([^"#?<>]{1,600})">"##).unwrap());
    let start = html
        .find("<div class=\"main\">")
        .context("not a manual table of contents")?;
    let title = TITLE
        .captures(html)
        .map(|c| squash(&c[1]))
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    let hrefs: Vec<String> = LINK
        .captures_iter(&html[start..])
        .map(|c| c[1].to_owned())
        .filter(|h| {
            !h.starts_with('/')
                && !h.starts_with("..")
                && !h.contains("://")
                && !h.contains("bundle")
        })
        .filter(|h| seen.insert(h.clone()))
        .collect();
    ensure!(
        !hrefs.is_empty(),
        "the table of contents has no procedure links"
    );
    Ok((title, hrefs))
}
fn from_hrefs(title: String, hrefs: &[String], page: &Url) -> Index {
    let entries = hrefs
        .iter()
        .filter_map(|h| {
            let url = page.join(h).ok()?;
            let path = h
                .trim_end_matches('/')
                .split('/')
                .map(decode)
                .collect::<Vec<_>>()
                .join(" / ");
            Some(Entry {
                path,
                url: url.to_string(),
            })
        })
        .collect();
    Index { title, entries }
}

/// Table-of-contents entries for a job, best first. The model picks among these.
pub fn rank<'a>(entries: &'a [Entry], terms: &[String], limit: usize) -> Vec<&'a Entry> {
    let words: BTreeSet<String> = terms
        .iter()
        .flat_map(|t| {
            t.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|w| w.len() >= 3 && !matches!(w.as_str(), "and" | "the" | "for" | "with"))
        .collect();
    let phrases: Vec<String> = terms
        .iter()
        .map(|t| t.to_lowercase())
        .filter(|t| t.contains(' '))
        .collect();
    let mut scored: Vec<(usize, &Entry)> = entries
        .iter()
        .filter_map(|e| {
            let path = e.path.to_lowercase();
            let tail: String = path.rsplitn(3, " / ").take(2).collect::<Vec<_>>().join(" ");
            let mut score: usize = words
                .iter()
                .map(|w| {
                    if tail.contains(w.as_str()) {
                        3
                    } else if path.contains(w.as_str()) {
                        1
                    } else {
                        0
                    }
                })
                .sum();
            if score == 0 {
                return None;
            }
            score += 4 * phrases.iter().filter(|p| path.contains(p.as_str())).count();
            if [
                "removing",
                "installing",
                "removal",
                "installation",
                "replac",
            ]
            .iter()
            .any(|k| tail.contains(k))
            {
                score += 2;
            }
            Some((score, e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.path.len().cmp(&b.1.path.len())));
    // The same page appears under several folders; keep one of each.
    let mut seen = BTreeSet::new();
    scored
        .into_iter()
        .filter(|(_, e)| {
            seen.insert(
                e.path
                    .rsplitn(3, " / ")
                    .take(2)
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        })
        .take(limit)
        .map(|(_, e)| e)
        .collect()
}

/// One procedure page in reading order: text steps and the figures that follow them.
pub fn parse_page(html: &str, url: &Url) -> Result<Page> {
    static MAIN: LazyLock<Selector> = LazyLock::new(|| Selector::parse("div.main").unwrap());
    static H1: LazyLock<Selector> = LazyLock::new(|| Selector::parse("h1").unwrap());
    let doc = Html::parse_document(html);
    let main = doc.select(&MAIN).next().context("not a manual page")?;
    let title = main
        .select(&H1)
        .next()
        .map(|h| squash(&h.text().collect::<String>()))
        .unwrap_or_default();
    let mut page = Page {
        url: url.to_string(),
        title,
        blocks: vec![],
        courtesy: None,
    };
    walk(main, url, &mut page);
    page.blocks.truncate(MAX_BLOCKS);
    Ok(page)
}
fn text_block(page: &mut Page, raw: &str) {
    let t = squash(raw);
    let t = t.trim_start_matches("--").trim();
    if t.chars().count() > 1 {
        page.blocks.push(Block::Text {
            text: t.chars().take(800).collect(),
        });
    }
}
fn walk(el: ElementRef, base: &Url, page: &mut Page) {
    static IMG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("img").unwrap());
    static CELL: LazyLock<Selector> = LazyLock::new(|| Selector::parse("td, th").unwrap());
    for child in el.children() {
        match child.value() {
            Node::Text(t) => text_block(page, t),
            Node::Element(e) => {
                let Some(c) = ElementRef::wrap(child) else {
                    continue;
                };
                let has_img = c.select(&IMG).next().is_some();
                match e.name() {
                    "h1" | "script" | "style" | "noscript" => {}
                    "img" => {
                        if let Some(src) = e.attr("src").and_then(|s| base.join(s).ok())
                            && src.host_str() == base.host_str()
                        {
                            page.blocks.push(Block::Image {
                                src: src.to_string(),
                                alt: e.attr("alt").unwrap_or_default().to_owned(),
                            });
                        }
                    }
                    "span" if e.classes().any(|k| k == "imageCourtesyNote") => {
                        page.courtesy = Some(squash(&c.text().collect::<String>()));
                    }
                    "p" | "li" | "h2" | "h3" | "h4" | "h5" | "dt" | "dd" | "caption"
                        if !has_img =>
                    {
                        text_block(page, &c.text().collect::<String>());
                    }
                    "tr" if !has_img => {
                        let cells: Vec<String> = c
                            .select(&CELL)
                            .map(|td| squash(&td.text().collect::<String>()))
                            .filter(|s| !s.is_empty())
                            .collect();
                        text_block(page, &cells.join(" | "));
                    }
                    _ => walk(c, base, page),
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const INDEX: &str = r#"<!DOCTYPE html><html><head><title>Repair and Diagnosis (Single Page) — 2015 Volkswagen GTI Autobahn, 2.0L Eng VIN 4, Automatic DCT Trans Service Manual ~ LEMON Manuals</title></head><body><div class="header"><a class="breadcrumb-part" href="/">Home</a></div><div class="main"><h1>Repair and Diagnosis (Single Page)</h1><a href="../Repair%20and%20Diagnosis/">split tree</a><ul><li class='li-folder'><a name="Drivelines/">Drivelines</a><ul>
<li><a href="Steering%20and%20Suspension/Front%20Suspension/Control%20Arm%2C%20Removing%20And%20Installing/Removing/">Removing</a>
<li><a href="Steering%20and%20Suspension/Front%20Suspension/Control%20Arm%2C%20Removing%20And%20Installing/Installing/">Installing</a>
<li><a href="Drivelines/Axle/Front%20Suspension/Control%20Arm%2C%20Removing%20And%20Installing/Removing/">Removing</a>
<li><a href="Engine/Cooling/Thermostat%2C%20Removing%20And%20Installing/">Thermostat, Removing And Installing</a>
<li><a href="Engine/Cooling/Coolant%20Pump/Specifications/">Specifications</a>
<li><a href="/bundle/x/">bundle</a>
</ul></ul></div></body></html>"#;
    pub(crate) const PAGE: &str = r#"<html><body><div class="header">Home</div><div class="main"><h1>Control Arm, Removing And Installing: Removing</h1><div>
  <p>-- Remove the wheel.</p><table class="clsArticleTable"><tr><td><div class="imageHolder"><img alt="GWWN40-1" src="/images25/GWWN40-1/"><span class="imageCourtesyNote">Courtesy of VOLKSWAGEN GROUP OF AMERICA, INC.</span></div></td></tr></table>
  <p>-- Loosen the bolts <span class="clsEmphBOLD">:T10149 </span> -1-.</p>
  <table><tr><td>Bolt</td><td>70 Nm + 90°</td></tr></table>
  <img src="https://evil.example/x.png"><script>alert(1)</script>
</div></div></body></html>"#;

    #[test]
    fn the_index_keeps_procedure_links_and_drops_navigation_and_bundles() {
        let (title, hrefs) = parse_index(INDEX).unwrap();
        assert_eq!(
            title,
            "2015 Volkswagen GTI Autobahn, 2.0L Eng VIN 4, Automatic DCT Trans"
        );
        assert_eq!(hrefs.len(), 5);
        let page = Url::parse("https://lemon-manuals.org.ua/VW/2015/GTI/Repair%20and%20Diagnosis%20%28Single%20Page%29/").unwrap();
        let index = from_hrefs(title, &hrefs, &page);
        assert_eq!(
            index.entries[0].path,
            "Steering and Suspension / Front Suspension / Control Arm, Removing And Installing / Removing"
        );
        let terms = vec!["control arm".to_owned(), "removing".to_owned()];
        let ranked = rank(&index.entries, &terms, 10);
        assert!(ranked[0].path.contains("Control Arm") && ranked[1].path.contains("Control Arm"));
        assert_eq!(
            ranked
                .iter()
                .filter(|e| e.path.contains("Control Arm"))
                .count(),
            2,
            "the copy of the removing page under another folder is dropped"
        );
        assert!(
            rank(&index.entries, &["thermostat".to_owned()], 10)[0]
                .path
                .contains("Thermostat")
        );
    }

    #[test]
    fn a_procedure_page_becomes_steps_with_their_figures_from_the_same_site() {
        let url = Url::parse("https://lemon-manuals.org.ua/VW/2015/GTI/x/Removing/").unwrap();
        let p = parse_page(PAGE, &url).unwrap();
        assert_eq!(p.title, "Control Arm, Removing And Installing: Removing");
        assert_eq!(
            p.blocks,
            [
                Block::Text {
                    text: "Remove the wheel.".into()
                },
                Block::Image {
                    src: "https://lemon-manuals.org.ua/images25/GWWN40-1/".into(),
                    alt: "GWWN40-1".into()
                },
                Block::Text {
                    text: "Loosen the bolts :T10149 -1-.".into()
                },
                Block::Text {
                    text: "Bolt | 70 Nm + 90°".into()
                },
            ]
        );
        assert_eq!(
            p.courtesy.as_deref(),
            Some("Courtesy of VOLKSWAGEN GROUP OF AMERICA, INC.")
        );
        let site = Site::configured();
        assert!(
            site.base("https://lemon-manuals.org.ua/Volkswagen/2015/GTI%20Autobahn/")
                .is_some()
        );
        assert!(site.base("https://charm.li/Audi/2005/A4/").is_some());
        assert!(
            site.base("https://lemon-manuals.org.ua/bundle/Volkswagen/2015/x/")
                .is_none()
        );
        assert!(
            site.base("https://example.org/Volkswagen/2015/GTI/")
                .is_none()
        );
        assert!(site.base("http://charm.li/Audi/2005/A4/").is_none());
    }

    #[tokio::test]
    #[ignore = "reads the real Golf Mk7 manual: its table of contents and one page (two requests)"]
    async fn the_real_manual_parses_and_ranks_a_control_arm_procedure() {
        let site = Site::configured();
        let base = site
            .base("https://lemon-manuals.org.ua/Volkswagen/2015/GTI%20Autobahn%2C%202.0L%20Eng%20VIN%204%2C%20Automatic%20DCT%20Trans/")
            .unwrap();
        let (index, fresh) = site.index(&base, None).await.unwrap();
        assert!(
            fresh.is_some() && index.entries.len() > 1000,
            "{}",
            index.entries.len()
        );
        assert!(index.title.contains("Volkswagen GTI"), "{}", index.title);
        let terms = vec![
            "control arm".to_owned(),
            "removing and installing".to_owned(),
        ];
        let ranked = rank(&index.entries, &terms, 40);
        println!(
            "{}",
            ranked
                .iter()
                .take(8)
                .map(|e| e.path.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
        let page = site.page(&ranked[0].url).await.unwrap();
        println!("{} · {} blocks", page.title, page.blocks.len());
        assert!(page.blocks.iter().any(|b| matches!(b, Block::Text { .. })));
    }
}
