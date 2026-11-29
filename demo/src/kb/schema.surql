-- Knowledge base built from docs/research. One guide's rows are replaced whenever its file hash changes.
-- Typed tables feed code (prices, checks, verdicts); `chunk` feeds retrieval and cited model answers.

DEFINE ANALYZER IF NOT EXISTS kb_text TOKENIZERS blank, class, punct FILTERS lowercase, ascii;

-- One Markdown source. kind: generation = "Buying Guide: <make> <model> <generation> (<years>)", playbook = procedure.
DEFINE TABLE IF NOT EXISTS guide SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kind ON guide TYPE string ASSERT $value IN ["generation", "playbook"];
DEFINE FIELD IF NOT EXISTS file ON guide TYPE string;
DEFINE FIELD IF NOT EXISTS sha256 ON guide TYPE string;
DEFINE FIELD IF NOT EXISTS title ON guide TYPE string;
DEFINE FIELD IF NOT EXISTS byline ON guide TYPE option<string>;
DEFINE FIELD IF NOT EXISTS make ON guide TYPE option<string>;
DEFINE FIELD IF NOT EXISTS model ON guide TYPE option<string>;
DEFINE FIELD IF NOT EXISTS generation ON guide TYPE option<string>;
DEFINE FIELD IF NOT EXISTS first_year ON guide TYPE option<int>;
-- NONE while the generation is still sold ("2019–present").
DEFINE FIELD IF NOT EXISTS last_year ON guide TYPE option<int>;
-- Observation date of the market price bands ("saved 28 Nov 2026"), not the byline.
DEFINE FIELD IF NOT EXISTS market_observed ON guide TYPE option<string>;
DEFINE FIELD IF NOT EXISTS problems ON guide TYPE array<string>;

-- Raw section lines, for citations (/research/<guide>/<section>#L<line>).
DEFINE TABLE IF NOT EXISTS section SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON section TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS key ON section TYPE string;
DEFINE FIELD IF NOT EXISTS heading ON section TYPE string;
DEFINE FIELD IF NOT EXISTS start ON section TYPE int;
DEFINE FIELD IF NOT EXISTS lines ON section TYPE array<string>;
DEFINE INDEX IF NOT EXISTS section_key ON section FIELDS guide, key UNIQUE;

-- Every typed row keeps its guide, source line and the guide's evidence label
-- (Verified, Sourced, Unknown, Rejected) where the table has one.

-- "At a glance": generation, years, body styles, not covered, overlap years.
DEFINE TABLE IF NOT EXISTS fact SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON fact TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON fact TYPE int;
DEFINE FIELD IF NOT EXISTS label ON fact TYPE option<string>;
DEFINE FIELD IF NOT EXISTS fact ON fact TYPE string;
DEFINE FIELD IF NOT EXISTS value ON fact TYPE string;

DEFINE TABLE IF NOT EXISTS engine SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON engine TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON engine TYPE int;
DEFINE FIELD IF NOT EXISTS label ON engine TYPE option<string>;
DEFINE FIELD IF NOT EXISTS name ON engine TYPE string;
DEFINE FIELD IF NOT EXISTS power_years ON engine TYPE string;
DEFINE FIELD IF NOT EXISTS gearboxes ON engine TYPE string;
DEFINE FIELD IF NOT EXISTS verdict ON engine TYPE string;

-- Asking-price bands. basis: year_and_mileage (joint table), registration_year, mileage.
-- low/median/high are EUR (p25, median, p75); NONE when the guide withholds them.
DEFINE TABLE IF NOT EXISTS price_band SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON price_band TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON price_band TYPE int;
DEFINE FIELD IF NOT EXISTS basis ON price_band TYPE string ASSERT $value IN ["year_and_mileage", "registration_year", "mileage"];
DEFINE FIELD IF NOT EXISTS group_label ON price_band TYPE string;
DEFINE FIELD IF NOT EXISTS year_from ON price_band TYPE option<int>;
DEFINE FIELD IF NOT EXISTS year_to ON price_band TYPE option<int>;
DEFINE FIELD IF NOT EXISTS mileage_band ON price_band TYPE string;
DEFINE FIELD IF NOT EXISTS low_eur ON price_band TYPE option<int>;
DEFINE FIELD IF NOT EXISTS median_eur ON price_band TYPE option<int>;
DEFINE FIELD IF NOT EXISTS high_eur ON price_band TYPE option<int>;
DEFINE FIELD IF NOT EXISTS n ON price_band TYPE int;
DEFINE INDEX IF NOT EXISTS price_band_guide ON price_band FIELDS guide, basis;

DEFINE TABLE IF NOT EXISTS reliability SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON reliability TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON reliability TYPE int;
DEFINE FIELD IF NOT EXISTS label ON reliability TYPE option<string>;
DEFINE FIELD IF NOT EXISTS source ON reliability TYPE string;
DEFINE FIELD IF NOT EXISTS measures ON reliability TYPE string;
DEFINE FIELD IF NOT EXISTS result ON reliability TYPE string;

DEFINE TABLE IF NOT EXISTS fault SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON fault TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON fault TYPE int;
DEFINE FIELD IF NOT EXISTS label ON fault TYPE option<string>;
DEFINE FIELD IF NOT EXISTS system ON fault TYPE string;
DEFINE FIELD IF NOT EXISTS fault ON fault TYPE string;
DEFINE FIELD IF NOT EXISTS applies_to ON fault TYPE string;
DEFINE FIELD IF NOT EXISTS symptoms ON fault TYPE string;
DEFINE FIELD IF NOT EXISTS sources ON fault TYPE string;

-- "Top-3 checks at a viewing": numbered checks with their steps and bad result.
DEFINE TABLE IF NOT EXISTS viewing_check SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON viewing_check TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON viewing_check TYPE int;
DEFINE FIELD IF NOT EXISTS rank ON viewing_check TYPE int;
DEFINE FIELD IF NOT EXISTS title ON viewing_check TYPE string;
DEFINE FIELD IF NOT EXISTS steps ON viewing_check TYPE array<string>;
DEFINE FIELD IF NOT EXISTS bad_result ON viewing_check TYPE option<string>;

-- "Walk away, deduct or ignore".
DEFINE TABLE IF NOT EXISTS verdict SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON verdict TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON verdict TYPE int;
DEFINE FIELD IF NOT EXISTS label ON verdict TYPE option<string>;
DEFINE FIELD IF NOT EXISTS finding ON verdict TYPE string;
DEFINE FIELD IF NOT EXISTS verdict ON verdict TYPE string;
DEFINE FIELD IF NOT EXISTS cost ON verdict TYPE string;

DEFINE TABLE IF NOT EXISTS recall SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON recall TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON recall TYPE int;
DEFINE FIELD IF NOT EXISTS label ON recall TYPE option<string>;
DEFINE FIELD IF NOT EXISTS recall ON recall TYPE string;
DEFINE FIELD IF NOT EXISTS affected ON recall TYPE string;
DEFINE FIELD IF NOT EXISTS risk ON recall TYPE string;
DEFINE FIELD IF NOT EXISTS sources ON recall TYPE option<string>;

-- Running and service costs. kind: tax (per engine), running, service (per job).
DEFINE TABLE IF NOT EXISTS cost SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON cost TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS line ON cost TYPE int;
DEFINE FIELD IF NOT EXISTS label ON cost TYPE option<string>;
DEFINE FIELD IF NOT EXISTS kind ON cost TYPE string ASSERT $value IN ["tax", "running", "service"];
DEFINE FIELD IF NOT EXISTS item ON cost TYPE string;
DEFINE FIELD IF NOT EXISTS detail ON cost TYPE array<string>;

-- Retrieval units: one paragraph, list item, table row or numbered check.
DEFINE TABLE IF NOT EXISTS chunk SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS guide ON chunk TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS section ON chunk TYPE string;
DEFINE FIELD IF NOT EXISTS heading ON chunk TYPE string;
DEFINE FIELD IF NOT EXISTS line ON chunk TYPE int;
DEFINE FIELD IF NOT EXISTS label ON chunk TYPE option<string>;
DEFINE FIELD IF NOT EXISTS text ON chunk TYPE string;
DEFINE INDEX IF NOT EXISTS chunk_guide ON chunk FIELDS guide;
DEFINE INDEX IF NOT EXISTS chunk_text ON chunk FIELDS text FULLTEXT ANALYZER kb_text BM25;

-- Embeddings live apart from chunks so a model change only replaces vectors.
-- The HNSW index is defined at runtime once the embedding dimension is known.
DEFINE TABLE IF NOT EXISTS chunk_vec SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS chunk ON chunk_vec TYPE record<chunk>;
DEFINE FIELD IF NOT EXISTS guide ON chunk_vec TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS model ON chunk_vec TYPE string;
DEFINE FIELD IF NOT EXISTS embedding ON chunk_vec TYPE array<float>;
DEFINE INDEX IF NOT EXISTS chunk_vec_chunk ON chunk_vec FIELDS chunk UNIQUE;

DEFINE TABLE IF NOT EXISTS kb_meta SCHEMALESS;

-- The owner's parts table (docs/research/*.csv): OEM numbers per fault or service job.
-- `guide` is derived from the vehicle name; it may point at a vehicle without a buying guide.
DEFINE TABLE IF NOT EXISTS part SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS file ON part TYPE string;
DEFINE FIELD IF NOT EXISTS line ON part TYPE int;
DEFINE FIELD IF NOT EXISTS guide ON part TYPE record<guide>;
DEFINE FIELD IF NOT EXISTS vehicle ON part TYPE string;
DEFINE FIELD IF NOT EXISTS job ON part TYPE string;
DEFINE FIELD IF NOT EXISTS part ON part TYPE string;
-- As written ("8E0407505A / 8E0407506A"); oem_numbers holds each number for validation.
DEFINE FIELD IF NOT EXISTS oem_text ON part TYPE string;
DEFINE FIELD IF NOT EXISTS oem_numbers ON part TYPE array<string>;
DEFINE FIELD IF NOT EXISTS fits ON part TYPE string;
DEFINE FIELD IF NOT EXISTS label ON part TYPE option<string>;
DEFINE FIELD IF NOT EXISTS basis ON part TYPE option<string>;
DEFINE FIELD IF NOT EXISTS sources ON part TYPE array<object>;
DEFINE FIELD IF NOT EXISTS sources[*].name ON part TYPE string;
DEFINE FIELD IF NOT EXISTS sources[*].url ON part TYPE string;
DEFINE FIELD IF NOT EXISTS image_url ON part TYPE option<string>;
DEFINE FIELD IF NOT EXISTS manual_url ON part TYPE option<string>;
DEFINE INDEX IF NOT EXISTS part_guide ON part FIELDS guide;
DEFINE TABLE IF NOT EXISTS part_file SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS sha256 ON part_file TYPE string;

-- Cars the buyer saved from a review, as shown when saved. Never touched by research sync.
DEFINE TABLE IF NOT EXISTS car SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS saved_at ON car TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON car TYPE string;
DEFINE FIELD IF NOT EXISTS sample ON car TYPE bool;
-- willhaben ad id; saving the same posting again updates its car.
DEFINE FIELD IF NOT EXISTS posting_id ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS url ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS read_method ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS read_at ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS published ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS posting_text ON car TYPE string;
DEFINE FIELD IF NOT EXISTS reader ON car TYPE string;
DEFINE FIELD IF NOT EXISTS title ON car TYPE string;
DEFINE FIELD IF NOT EXISTS summary ON car TYPE string;
DEFINE FIELD IF NOT EXISTS guide ON car TYPE option<record<guide>>;
DEFINE FIELD IF NOT EXISTS guide_key ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS match_reason ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS year ON car TYPE option<int>;
DEFINE FIELD IF NOT EXISTS km ON car TYPE option<int>;
DEFINE FIELD IF NOT EXISTS ask_cents ON car TYPE option<int>;
DEFINE FIELD IF NOT EXISTS difference_cents ON car TYPE option<int>;
-- Review sections exactly as the buyer page rendered them.
DEFINE FIELD IF NOT EXISTS market ON car TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS price_note ON car TYPE string;
DEFINE FIELD IF NOT EXISTS next ON car TYPE string;
DEFINE FIELD IF NOT EXISTS checks ON car TYPE array<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS applies ON car TYPE array<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS applies_note ON car TYPE option<string>;
DEFINE FIELD IF NOT EXISTS seller_message ON car TYPE string;
DEFINE INDEX IF NOT EXISTS car_posting ON car FIELDS posting_id;

-- One row per posting field the reader reported, in reading order.
DEFINE TABLE IF NOT EXISTS car_fact SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS car ON car_fact TYPE record<car>;
DEFINE FIELD IF NOT EXISTS n ON car_fact TYPE int;
DEFINE FIELD IF NOT EXISTS field ON car_fact TYPE string;
DEFINE FIELD IF NOT EXISTS value ON car_fact TYPE option<string>;
DEFINE FIELD IF NOT EXISTS quote ON car_fact TYPE option<string>;
DEFINE FIELD IF NOT EXISTS label ON car_fact TYPE string;
DEFINE INDEX IF NOT EXISTS car_fact_car ON car_fact FIELDS car;

-- Parts-table rows the model judged to fit this car.
DEFINE TABLE IF NOT EXISTS car_part SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS car ON car_part TYPE record<car>;
DEFINE FIELD IF NOT EXISTS part ON car_part TYPE record<part>;
DEFINE FIELD IF NOT EXISTS n ON car_part TYPE int;
DEFINE FIELD IF NOT EXISTS why ON car_part TYPE string;
DEFINE FIELD IF NOT EXISTS model ON car_part TYPE string;
DEFINE INDEX IF NOT EXISTS car_part_car ON car_part FIELDS car;

-- Playbook answers to "which part is this?" questions, validated against the parts table.
DEFINE TABLE IF NOT EXISTS part_answer SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS car ON part_answer TYPE record<car>;
DEFINE FIELD IF NOT EXISTS asked_at ON part_answer TYPE string;
DEFINE FIELD IF NOT EXISTS question ON part_answer TYPE string;
DEFINE FIELD IF NOT EXISTS model ON part_answer TYPE string;
DEFINE FIELD IF NOT EXISTS answer ON part_answer TYPE object FLEXIBLE;
DEFINE INDEX IF NOT EXISTS part_answer_car ON part_answer FIELDS car;

-- Workshop-manual pages read on demand (LEMON Manuals / CHARM), kept 30 days so a manual's
-- 7 MB table of contents and each procedure page are fetched once, not per question.
DEFINE TABLE IF NOT EXISTS manual_index SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS url ON manual_index TYPE string;
DEFINE FIELD IF NOT EXISTS fetched_at ON manual_index TYPE string;
DEFINE FIELD IF NOT EXISTS title ON manual_index TYPE string;
DEFINE FIELD IF NOT EXISTS hrefs ON manual_index TYPE array<string>;
DEFINE TABLE IF NOT EXISTS manual_page SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS url ON manual_page TYPE string;
DEFINE FIELD IF NOT EXISTS fetched_at ON manual_page TYPE string;
DEFINE FIELD IF NOT EXISTS page ON manual_page TYPE object FLEXIBLE;

-- Step-by-step repair guides built for a saved car from its workshop manual.
DEFINE TABLE IF NOT EXISTS repair_guide SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS car ON repair_guide TYPE record<car>;
DEFINE FIELD IF NOT EXISTS asked_at ON repair_guide TYPE string;
DEFINE FIELD IF NOT EXISTS topic ON repair_guide TYPE string;
DEFINE FIELD IF NOT EXISTS model ON repair_guide TYPE string;
DEFINE FIELD IF NOT EXISTS guide ON repair_guide TYPE object FLEXIBLE;
DEFINE INDEX IF NOT EXISTS repair_guide_car ON repair_guide FIELDS car;

-- The buyer's own tools (one toolkit per workbench): ticked kit tools and additions.
DEFINE TABLE IF NOT EXISTS toolkit SCHEMALESS;

-- The buyer's service answers for one saved car, keyed by task: car_service:<car key>.
DEFINE TABLE IF NOT EXISTS car_service SCHEMALESS;
