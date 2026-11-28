// Loaded by the workbench, but never stores listing data in the browser.
configuration.then(async config => {
  if (!config.saved_cars) return;
  const garage = $('garage'), panel = $('inspection'), menu = $('saved-list'), msg = $('garage-msg');
  garage.hidden = false;
  const label = s => s.replaceAll('_', ' ');
  const api = id => '/api/cars/' + encodeURIComponent(id);
  let busy = false;
  async function act(work) {
    if (busy) return;
    busy = true;
    msg.textContent = 'Working…';
    garage.setAttribute('aria-busy', 'true');
    try { await work(); msg.textContent = ''; }
    catch (err) { msg.textContent = err.message; }
    finally { busy = false; garage.removeAttribute('aria-busy'); }
  }
  function button(text, work) {
    const b = node('button', text); b.type = 'button'; b.onclick = () => act(work); return b;
  }
  async function refresh() {
    const {cars} = await request('/api/cars');
    menu.replaceChildren(node('h3', 'Saved cars (' + cars.length + ')'));
    const more = node('details', ''); more.append(node('summary', 'Show more cars'));
    cars.forEach((c,i) => (i < 3 ? menu : more).append(button(`${c.make || 'Car'} · ${c.id.slice(0,8)} · ${label(c.stage)}`, async () => show(await request(api(c.id))))));
    if (cars.length > 3) menu.append(more);
    if (!cars.length) menu.append(node('small', 'No saved cars for this local account.'));
  }
  function show(view) {
    const c=view.car, current=view.next_card, when = new Date(c.saved_at * 1000);
    const action = async data => { show(await request(api(c.id), {revision:c.revision, ...data})); await refresh(); };
    panel.replaceChildren(node('strong', `${c.facts.make || 'Car'} · ${c.id.slice(0,8)} · ${c.mode}`));
    const snapshot = node('details',''); snapshot.append(node('summary','Saved listing quotes'));
    for (const field of ['make','year','km','price']) snapshot.append(node('p', `${field}: ${c.facts[field] || 'unknown'} · ${c.facts[field] ? 'sourced from submitted listing' : 'no retained quote'}`));
    snapshot.append(node('small', `Asking price, not sale price. Saved ${when.toLocaleDateString()}${Date.now()-when.getTime()>30*86400000?' · possibly out of date':''}.`));
    panel.append(snapshot, node('p', `${label(c.stage)} · ${c.answers.length}/${view.total_cards} answers saved`));
    if (c.stage === 'visit_decision') panel.append(button('Start inspection', () => action({kind:'visit'})), ' ', button('Drop this car', () => action({kind:'drop'})));
    if (current) {
      panel.append(node('h3', `Card ${c.answers.length + 1} of ${view.total_cards}`), node('p', current.prompt));
      for (const [value,text] of [['looks_fine','Looks fine'],['not_sure','Not sure'],['problem','Problem']]) panel.append(button(text, () => action({kind:'answer',card:current.id,answer:value})), ' ');
    }
    if (c.answers.length) {
      const history=node('details',''); history.append(node('summary','Saved answers'));
      for (const a of c.answers) history.append(node('p', `${label(a.card)}: ${label(a.answer)}`));
      panel.append(history);
    }
    const link=node('a','Checklist source · project demo'); link.href=view.source; link.target='_blank'; link.rel='noopener'; panel.append(link, node('br',''));
    panel.append(button('Delete saved car',async()=>{
      if (!confirm('Delete this car and all its saved answers?')) return;
      const r=await fetch(api(c.id),{method:'DELETE'}); if (!r.ok) throw Error(`Delete failed (${r.status}). Reopen the car.`);
      panel.textContent='Car deleted.'; await refresh();
    }));
  }
  $('save-car').onsubmit = e => {
    e.preventDefault(); act(async()=>{show(await request('/api/cars',{text:$('listing').value, mode:$('car-mode').value})); await refresh();});
  };
  await act(refresh);
}).catch(() => { /* The configuration error is already shown in the status bar. */ });