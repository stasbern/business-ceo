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
    cars.forEach((c,i) => (i < 3 ? menu : more).append(button(`${c.fictional ? 'Example: ' : ''}${c.make || 'Car'} · ${c.id.slice(0,8)} · ${label(c.stage)}`, async () => show(await request(api(c.id))))));
    if (cars.length > 3) menu.append(more);
    if (!cars.length) menu.append(node('small', 'No saved cars for this local account.'));
  }
  function show(view) {
    const c=view.car, current=view.next_card, when = new Date(c.saved_at * 1000);
    const action = async data => { show(await request(api(c.id), {revision:c.revision, ...data})); await refresh(); };
    panel.replaceChildren(node('strong', `${c.facts.make || 'Car'} · ${c.id.slice(0,8)} · ${c.mode}`));
    if (c.example_id) panel.append(node('p', `Fictional example: ${c.example_id}. Not market evidence.`));
    if (view.professional_check) {
      const alert=node('section',''); alert.className='draft';
      alert.append(node('h3','Professional check before payment'),node('p',view.professional_check.text),sourceLink('ÖAMTC Kaufüberprüfung',view.professional_check.source)); panel.append(alert);
    }
    const snapshot = node('details',''); snapshot.append(node('summary','Saved listing quotes'));
    for (const field of ['make','year','km','price']) snapshot.append(node('p', `${field}: ${c.facts[field] || 'unknown'} · ${c.facts[field] ? 'sourced from submitted listing' : 'no retained quote'}`));
    snapshot.append(node('small', `Asking price, not sale price. Listing snapshot ${view.price_date || 'unknown'}${view.price_stale?' · possibly out of date':''}. Saved ${when.toLocaleDateString()}.`));
    panel.append(snapshot, node('p', `${label(c.stage)} · ${c.answers.length}/${view.total_cards} answers saved`));
    if(c.stage === 'visit_decision') panel.append(modelChecks(c.model_checks));
    if (c.stage === 'visit_decision') panel.append(button('Start inspection', () => action({kind:'visit'})), ' ', button('Drop this car', () => action({kind:'drop'})));
    if (current) {
      panel.append(node('h3', `Card ${c.answers.length + 1} of ${view.total_cards}`), node('p', current.prompt));
      const check=c.model_checks?.checks?.find(k=>k.id===current.id);
      if(check) panel.append(sourceLink(`Model guide · ${check.part} · p. ${check.page}`,`${c.model_checks.source.url}#page=${check.page}`),node('small','Record your observation, not an automatic diagnosis.'));
      for (const [value,text] of [['looks_fine','Looks fine'],['not_sure','Not sure'],['problem','Problem']]) panel.append(button(text, () => action({kind:'answer',card:current.id,answer:value})), ' ');
    }
    if (c.answers.length) {
      const history=node('details',''); history.append(node('summary','Saved answers'));
      for (const a of c.answers) history.append(node('p', `${label(a.card)}: ${label(a.answer)}`));
      panel.append(history);
    }
    panel.append(negotiation(view,action,act));
    if(c.model_checks?.label==='sourced'){
      const ask = disclosure('Ask AI about this car’s guide'), form = node('form', ''), labelQ = node('label', 'Question about the reviewed checks '), q = node('textarea', ''), lang = node('select', ''), labelL = node('label', 'Answer language '), out = node('p', '');
      q.required = true;
      q.maxLength = 1000;
      q.placeholder = 'What should I ask about oil loss?';
      labelQ.append(q);
      lang.add(new Option('English', 'en'));
      lang.add(new Option('Deutsch', 'de'));
      labelL.append(lang);
      out.setAttribute('role', 'status');
      const send = node('button', 'Find a cited model-guide answer');
      send.type = 'submit';
      form.append(labelQ, labelL, send, out);
      ask.append(node('small', 'Searches only the guide saved for this car. Does not send your budget, estimates or observations and never changes the inspection.'), form);
      panel.append(ask);
      form.onsubmit = async e => {
        e.preventDefault();
        send.disabled = true;
        out.textContent = 'Searching this guide…';
        try {
          const r = await request(api(c.id) + '/ask-guide', {question: q.value, language: lang.value}), a = r.answer;
          out.textContent = a.quote || a.reason;
          if (a.source) out.append(' ', sourceLink('Reviewed check · publisher page', a.source));
        } catch (err) {
          out.textContent = err.message;
        } finally {
          send.disabled = false;
        }
      };
    }
    const link=node('a','Checklist source · project demo'); link.href=view.source; link.target='_blank'; link.rel='noopener'; panel.append(link, node('br',''));
    const pack=node('a','Download mechanic handoff (.txt)'); pack.href=view.export_url; pack.download=''; panel.append(pack,node('br',''));
    panel.append(button('Delete saved car',async()=>{
      if (!confirm('Delete this car and all its saved answers?')) return;
      const r=await fetch(api(c.id),{method:'DELETE'}); if (!r.ok) throw Error(`Delete failed (${r.status}). Reopen the car.`);
      panel.textContent='Car deleted.'; await refresh();
    }));
  }
  $('save-car').onsubmit = e => {
    e.preventDefault(); act(async()=>{show(await request('/api/cars',{text:$('listing').value, mode:$('car-mode').value})); await refresh();});
  };
  $('facts').addEventListener('submit', e=>{
    const form=e.target.closest('form[data-preview-id]'); if(!form)return; e.preventDefault();
    act(async()=>{
      const car=await request('/api/cars/from-preview/'+encodeURIComponent(form.dataset.previewId),{mode:form.elements.mode.value});
      form.replaceChildren(node('small','Saved without another AI call.'));show(car);garage.scrollIntoView();panel.tabIndex=-1;panel.focus();await refresh();
    });
  });
  $('market-result').addEventListener('click', e => {
    const start=e.target.closest('button[data-inspect-example]'); if(!start) return;
    act(async()=>{
      start.disabled=true;
      try { show(await request('/api/cars/from-example/'+encodeURIComponent(start.dataset.inspectExample),{})); garage.scrollIntoView(); panel.tabIndex=-1; panel.focus(); await refresh(); }
      finally { start.disabled=false; }
    });
  });
  await act(refresh);
}).catch(() => { /* The configuration error is already shown in the status bar. */ });