# OEM Part Number & Diagram Lookup — Agent Playbook

Generalized, tool-driven procedure for identifying an OEM part number and its
exploded diagram for any vehicle, using only free sources. Designed to be
executed by an agent with web-fetch, browser, and terminal tools.

Companion case study: [finding-oem-part-numbers.md](finding-oem-part-numbers.md)

## Inputs

- Vehicle: make, model, generation/chassis code, model year — or a VIN.
- Target part: plain-language description + position (side, front/rear).

## Step 1 — Decode the VIN (if provided)

- EU/Asian VINs: manual position decode (WMI chars 1–3, platform chars 7–8,
  model year char 10, plant char 11) or a free VIN decoder site.
- US-market vehicles: NHTSA vPIC API, no key:
  `https://vpic.nhtsa.dot.gov/api/vehicles/DecodeVin/<VIN>?format=json`
- Record: platform code, facelift vs pre-facelift, drivetrain, plant.
  Facelift boundaries change part-number suffixes — note the exact MY.

## Step 2 — Identify the parts-catalog group

Learn the manufacturer's catalog structure:

- VAG (VW/Audi/SEAT/Škoda): ETKA main groups. Part number layout
  `LLL GGG SSS R` = platform, main group (e.g. 825 underbody trim, 8xx body),
  subgroup/item, revision suffix.
- BMW: ETK/RealOEM group numbers.
- Toyota/Lexus: EPC group codes (ilcats.ru, 7zap).
- If unsure of the group: search `<make> <model> <part description> exploded diagram`
  and note the group from dealer/catalog pages in results.

## Step 3 — Find candidate part numbers

Search (DuckDuckGo HTML endpoint works well for fetch-based search):

```
<make> <model> <chassis> <part description> <side/position> part number <base number if known>
```

Harvest from these source types (all free to browse):

- Dealer catalogs: ecstuning.com, audioemparts.com, lllparts.co.uk
- Breaker listings (eBay/ebay.co.uk): valuable because they state the
  **stamped part number and donor car year** — real-world confirmation.
- Aftermarket cross-references: gepco, vaico, febi, bosch catalogs.

Rule: the same base number with multiple suffix letters (A/E/L/M...) means
revisions — the correct suffix depends on MY/facelift/PR codes.

## Step 4 — Get the exploded diagram

Source ladder, in order of preference:

1. **Dealer page embedding a free ETKA mirror** — fetch the product page for a
   known part number; lllparts.co.uk embeds catalog-parts.org diagrams plus the
   full position/part list. No login. Download the image directly with
   `Invoke-WebRequest`.
2. **Free ETKA mirrors directly** — `catalog-parts.org` (image URLs like
   `/catalogs/audi/Bilder/711/711825000.png`), `ilcats.ru` (Toyota),
   `realoem.com` (BMW).
3. **JS-driven catalogs needing a browser** — 7zap, epc-data: fetch only
   returns marketing pages; drive with browser tools. Note: 7zap shows a
   free-account wall before entering the catalog — do not create accounts on
   the user's behalf; report that the user must register (free) to proceed.
4. **Community sources** — model-specific forums, workshop manuals (erWin
   paid), Reddit — for parts not in free EPCs.

## Step 5 — VIN-exact confirmation

- Cross-check MY/facelift/PR codes (equipment codes on the build-sheet sticker
  — VAG: spare wheel well or service book) against the catalog's applicability
  notes.
- Watch for platform-prefix changes mid-series (e.g. `4G0...` vs `4G8...` =
  parts sourced from a sibling platform section).
- Present: part number + suffix, position number on the diagram, diagram file,
  fastener/clip numbers, and supersession warnings.

## Guardrails

- Never create accounts, accept ToS, or solve CAPTCHAs on the user's behalf —
  report the wall and let the user continue manually.
- Manual/per-lookup use only; bulk scraping violates these sites' ToS.
- Save artifacts (diagram PNGs, notes) into the workspace and reference them
  with relative links so the research is reproducible.
- Always state which sources confirmed a number (dealer page, breaker listing,
  diagram) and flag anything verified only by a single low-trust source.

## Source cheat sheet (verified 2026-11)

| Source | Brand coverage | Diagrams | Login needed | Fetchable |
|---|---|---|---|---|
| catalog-parts.org | VAG | yes (ETKA) | no | yes (direct image URLs) |
| lllparts.co.uk | VAG, BMW, MB, others | embeds ETKA | no | yes |
| realoem.com | BMW/Mini | yes | no | yes |
| ilcats.ru | Toyota/Lexus | yes | no | partial |
| 7zap.com | 70 brands | yes | free account | no (JS) |
| epc-data.com | VAG, others | yes | limits | no (JS) |
| ecstuning.com | VAG, BMW, MB | partial | no | yes |
| audioemparts.com | Audi (US dealer) | no | no | yes |
| NHTSA vPIC API | VIN decode (US) | n/a | no | yes (JSON) |
