// Display only: all decisions, arithmetic and text arguments come from saved Rust evidence.
function negotiation(view, action, act) {
  const c = view.car, data = c.finances, sheet = view.worksheet;
  const box = node('section', '');
  box.className = 'draft';
  const euros = v => new Intl.NumberFormat('en-IE', {style: 'currency', currency: 'EUR'}).format(v / 100);
  const when = d => `${d}${(Date.parse(new Date().toISOString().slice(0,10))-Date.parse(d))/86400000>30?' · possibly out of date':''}`;
  const evidenceLink = (title, src, card) => sourceLink(title, src.startsWith('quote:') ? `/api/cars/${encodeURIComponent(c.id)}/cost/${encodeURIComponent(card)}` : src);
  function field(form, title, type = 'text', value = '', required = true) {
    const lab = node('label', title + ' '), input = node('input', '');
    input.type = type;
    input.required = required;
    input.value = value;
    lab.append(input);
    form.append(lab);
    return input;
  }
  function amount(form, title, cents, optional = false) {
    const input = field(form, title + ' (EUR)', 'text', cents == null ? '' : (cents / 100).toFixed(2), !optional);
    input.inputMode = 'decimal';
    input.pattern = '[0-9]{1,7}([.,][0-9]{1,2})?';
    return () => {
      if (!input.value) return null;
      const [whole, dec = ''] = input.value.replace(',', '.').split('.');
      return Number(whole) * 100 + Number(dec.padEnd(2, '0'));
    };
  }
  function save(form, title, read) {
    const b = node('button', title);
    b.type = 'submit';
    form.append(b);
    form.onsubmit = e => {
      e.preventDefault();
      act(() => action(read()));
    };
  }
  function remove(title, change) {
    const b = node('button', title);
    b.type = 'button';
    b.className = 'secondary';
    b.onclick = () => act(() => action(change));
    return b;
  }
  box.append(node('h3', 'Negotiation worksheet'), node('strong', sheet.status.replaceAll('_', ' ')), node('p', sheet.reason));
  box.append(node('small', c.example_id ? 'Fictional exercise. These asks and demo repair estimates are not Austrian market evidence.' : 'Buyer-entered evidence. No live market lookup. Asking prices, not sale prices.'));
  if (sheet.oldest_input_date) box.append(node('small', `Asking prices, not sale prices. Oldest worksheet input: ${when(sheet.oldest_input_date)}.`));
  for (const w of sheet.warnings) box.append(node('p', w));
  if (sheet.bands) {
    const b = sheet.bands;
    box.append(node('p', `Great deal: below ${euros(b.floor)}. Fair: ${euros(b.floor)}–${euros(b.ceiling)}. Walk away above ${euros(b.ceiling)}.`));
  }
  const math = disclosure('Calculation and asking-price sources');
  math.append(node('p', 'Asking prices, not sale prices. Only same-model, same-generation peers count.'));
  sheet.steps.forEach(s => math.append(node('p', s)));
  const peerList = node('ul', '');
  data.peers.forEach(p => {
    const li = node('li', `${p.id}: ${euros(p.cents)} · ${when(p.date)} · `);
    li.append(sourceLink('asking-price source', p.source));
    if (!c.example_id) li.append(' ', remove('Remove ' + p.id, {kind: 'remove_peer', peer_id: p.id}));
    peerList.append(li);
  });
  math.append(peerList);
  box.append(math);
  if (!c.example_id) {
    const add = disclosure('Add a comparable asking price'), f = node('form', '');
    f.append(node('small', 'Use a distinct car of the same model and generation. Exclude this car and cross-posted duplicates. Use an anonymous vehicle code. Links are recorded, not fetched.'));
    const id = field(f, 'Vehicle code'), ask = amount(f, 'Asking price'), url = field(f, 'Public listing URL (HTTPS)', 'url'), date = field(f, 'Date checked', 'date');
    save(f, 'Add tier-one peer', () => ({kind: 'add_peer', peer: {id: id.value.trim(), cents: ask(), source: url.value.trim(), date: date.value}}));
    add.append(f);
    box.append(add);
  }
  const budget = disclosure('Purchase budget, reserve and limits'), f = node('form', ''), s = data.settings;
  f.append(node('small', 'Optional, for this car. Blank = unknown; zero workshop budget is an explicit choice. Reserve is not added to purchase money.'));
  const purchase = amount(f, 'Purchase budget', s.purchase, true), reserve = amount(f, 'Reserve', s.reserve, true), workshop = amount(f, 'Workshop budget', s.workshop, true);
  const one = field(f, 'Single repair limit (%)', 'number', s.single_pct), total = field(f, 'Combined repair limit (%)', 'number', s.total_pct);
  for (const i of [one, total]) {
    i.min = 1;
    i.max = 100;
    i.step = 1;
  }
  save(f, 'Save budget and limits', () => ({kind: 'budget', settings: {purchase: purchase(), reserve: reserve(), workshop: workshop(), single_pct: Number(one.value), total_pct: Number(total.value)}}));
  budget.append(f);
  box.append(budget);
  if (sheet.rows.length) {
    const finds = disclosure(`Observations and estimates (${sheet.rows.length})`);
    for (const r of sheet.rows) {
      const item = node('section', '');
      item.append(node('h4', `${r.part} · ${r.class}`), node('p', `Your answer: ${r.answer.replaceAll('_',' ')}`));
      const q = r.estimate;
      if (q) {
        item.append(node('p', `${euros(q.low)}–${euros(q.high)} · ${when(q.date)}`), evidenceLink('Cost source: ' + q.source, q.source, r.card), ' ', remove('Remove estimate', {kind: 'remove_estimate', card: r.card}));
      }
      if (c.model_checks?.checks?.some(k => k.id === r.card)) {
        const edit = disclosure(q ? 'Replace estimate' : 'Record dated repair evidence'), form = node('form', '');
        form.append(node('small', 'Only record an assessment you actually have. A guide that mentions a risk is not a price quote. Do not enter contact details.'));
        const kind = node('select', '');
        const lab = node('label', 'Documented classification ');
        kind.add(new Option('Fixable', 'fixable'));
        kind.add(new Option('Cosmetic', 'cosmetic'));
        kind.value = q?.class || 'fixable';
        lab.append(kind);
        form.append(lab);
        const lo = amount(form, 'Low estimate', q?.low), hi = amount(form, 'High estimate', q?.high), src = field(form, 'Cost source: HTTPS link or private reference (quote:Q-42)', 'text', q?.source?.startsWith('/') ? '' : q?.source || ''), d = field(form, 'Estimate date', 'date', q?.date || '');
        const help = field(form, 'I lack the skill and need workshop help', 'checkbox', '', false);
        help.checked = q?.needs_workshop || false;
        save(form, 'Save estimate', () => ({kind: 'estimate', card: r.card, estimate: {class: kind.value, low: lo(), high: hi(), source: src.value.trim(), date: d.value, needs_workshop: help.checked}}));
        edit.append(form);
        item.append(edit);
      }
      finds.append(item);
    }
    box.append(finds);
  }
  if (sheet.arguments.length) {
    const drafts = disclosure('Negotiation drafts · German and English');
    for (const a of sheet.arguments) {
      const de = node('p', a.de);
      de.lang = 'de';
      drafts.append(de, node('p', a.en), evidenceLink('Estimate · ' + when(a.evidence.date), a.evidence.source, a.card));
    }
    box.append(drafts);
  }
  return box;
}