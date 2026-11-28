// This panel only reads the bundled reports. It never reads the listing field or saved car.
(() => {
  const browser = $('example-browser'), picker = $('market-case'), result = $('market-result');
  const eur = new Intl.NumberFormat('en-IE', {style:'currency', currency:'EUR', maximumFractionDigits:0});
  let market, loading = false;

  browser.addEventListener('toggle', async () => {
    if (!browser.open || market || loading) return;
    loading = true;
    result.textContent = 'Loading frozen examples…';
    try {
      const data = await request('/api/examples');
      if (data.synthetic !== true || !data.cases.length) throw Error('Frozen examples unavailable.');
      for (const c of data.cases) picker.add(new Option(c.title, c.id));
      market = data;
      picker.disabled = false;
      result.textContent = 'Choose a listing to see its sample and verdict.';
    } catch (e) {
      result.textContent = `${e.message} Close and reopen the examples to retry.`;
    } finally { loading = false; }
  });

  picker.addEventListener('change', () => {
    const c = market?.cases.find(entry => entry.id === picker.value);
    if (!c) { result.textContent = 'Choose a listing to see its sample and verdict.'; return; }
    const stamp = `Fictional snapshot · ${market.snapshot_date}${market.possibly_out_of_date ? ' · possibly out of date' : ''}`;
    const grid = node('div', ''); grid.className = 'grid';

    const verdict = node('article', '');
    const decision = node('p', c.verdict[0].toUpperCase() + c.verdict.slice(1)); decision.className = 'verdict';
    verdict.append(node('h3', `Visit verdict: ${c.title}`), decision, node('p', c.reason),
      node('small', stamp), sourceLink('Source: fictional listing and rule inputs · sourced', c.source));

    const price = node('article','');
    price.append(node('h3', 'Asking-price comparison'), node('p', `Listing: ${eur.format(c.asking_eur)} · ${c.sample_size} comparable cars`));
    // Rust withholds the entire comparison for a thin sample. The UI never infers it.
    price.append(node('strong', c.price_note));
    if (c.comparison) price.append(node('p', `Sample range: ${eur.format(c.comparison.low_eur)} – ${eur.format(c.comparison.high_eur)}`));
    price.append(node('small', `${market.price_basis} ${stamp}. Price position: ${c.price_label}.`));

    const sample = disclosure('Inspect the sample prices');
    const first = node('ul',''), rest = node('ul','');
    c.peers.forEach(([id, amount], i) => (i < 3 ? first : rest).append(node('li', `${id}: ${eur.format(amount)}`)));
    sample.append(first);
    if (c.peers.length > 3) {
      const more = disclosure(`Show ${c.peers.length - 3} more`); more.append(rest); sample.append(more);
    }
    price.append(sample, sourceLink('Source: frozen asking prices · sourced', c.source));
    grid.append(verdict, price);
    const prep = node('article',''); prep.append(modelChecks(c.model_checks));
    configuration.then(config => {
      if (!config.saved_cars) { prep.append(node('small','Use the saved-cars workbench task to take this example through an inspection.')); return; }
      const start = node('button','Save example for inspection'); start.type='button'; start.dataset.inspectExample=c.id;
      prep.append(start, node('small','Creates a fictional car in this local account. No AI or marketplace call.'));
    }).catch(() => {});
    result.replaceChildren(grid, prep);
  });
})();
