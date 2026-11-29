'use strict';
const el = id => document.getElementById(id);
function item(tag, text) {
  const n = document.createElement(tag);
  n.textContent = text;
  return n;
}
function cite(path, text = 'Read the source') {
  const a = item('a', text);
  a.href = path;
  a.target = '_blank';
  a.rel = 'noopener';
  return a;
}
function btn(text, fn, cls) {
  const b = item('button', text);
  b.type = 'button';
  b.onclick = fn;
  if (cls) b.className = cls;
  return b;
}
// Runs one action from a button without moving the page: the box it was pressed in (its
// data-key) keeps its place on screen after the redraw, the button shows it is working,
// and an error is shown in that box instead of at the top of the section.
async function inPlace(button, run) {
  const box = button.closest('[data-key]'), key = box?.dataset.key, top = box?.getBoundingClientRect().top;
  button.disabled = true;
  button.classList.add('working');
  let error;
  try {
    await run();
  } catch (e) {
    error = e.message;
  } finally {
    const again = key && document.querySelector(`[data-key="${CSS.escape(key)}"]`);
    const note = error && item('p', error);
    if (note) note.className = 'notice error';
    if (again) {
      window.scrollBy(0, again.getBoundingClientRect().top - top);
      if (note) {
        if (again.tagName === 'DETAILS') again.open = true;
        again.append(note);
      }
    } else if (note && button.isConnected) {
      button.after(note);
    }
    if (button.isConnected) {
      button.disabled = false;
      button.classList.remove('working');
    }
  }
}
// A button for an action that redraws the parts or service section.
function act(text, run) {
  const b = item('button', text);
  b.type = 'button';
  b.onclick = () => inPlace(b, run);
  return b;
}
function badge(text, kind) {
  const s = item('span', text);
  s.className = `badge${kind ? ' ' + kind : ''}`;
  return s;
}
const cap = s => s ? s[0].toUpperCase() + s.slice(1) : s;
// kind 'error' boxes the message in red and brings it into view; 'busy' adds a spinner; none is plain text.
function say(node, text, kind) {
  node.textContent = text;
  node.classList.remove('notice', 'error', 'busy');
  if (kind && text) node.classList.add('notice', kind);
  if (kind === 'error' && text) node.scrollIntoView({block: 'nearest', behavior: 'smooth'});
}
const eur = c => new Intl.NumberFormat('en-IE', {style: 'currency', currency: 'EUR', minimumFractionDigits: c % 100 ? 2 : 0, maximumFractionDigits: 2}).format(c / 100);
const num = n => n.toLocaleString('en-IE');
async function post(path, body, signal) {
  return request('POST', path, body, signal);
}
async function request(method, path, body, signal) {
  const init = {method, signal};
  if (body !== undefined) {
    init.headers = {'Content-Type': 'application/json'};
    init.body = JSON.stringify(body);
  }
  const r = await fetch(path, init);
  if (!r.ok) {
    const e = await r.json().catch(() => ({}));
    throw Error(e.error || 'The request failed. Please try again.');
  }
  return r.status === 204 ? null : r.json();
}
function ext(url, text) {
  const a = item('a', text);
  a.href = url;
  a.target = '_blank';
  a.rel = 'noopener noreferrer';
  return a;
}
let active, run = 0, controller, answers = [], noteUrl;
function reset() {
  ++run;
  controller?.abort();
  busy(false);
  if (noteUrl) {
    URL.revokeObjectURL(noteUrl);
    noteUrl = null;
  }
  if (active) {
    clearDraft();
    el('by-link').reset();
  }
  el('report').hidden = true;
  el('start').hidden = false;
  say(el('status'), '');
  active = null;
  loadGarage();
  el('posting-url').focus();
}
el('again').onclick = reset;
el('cancel').onclick = reset;
function busy(on) {
  for (const b of el('start').querySelectorAll('button:not(#cancel)')) b.disabled = on;
  el('cancel').hidden = !on;
}
async function review(input) {
  const id = ++run;
  controller?.abort();
  controller = new AbortController();
  busy(true);
  say(el('status'), input.kind === 'sample' ? 'Preparing the example…' : 'Reading the posting with your chat model and matching it against the research. A self-hosted model can take a few minutes…', 'busy');
  try {
    const r = await post('/api/buyer/review', input, controller.signal);
    if (id !== run) return;
    show(r, id);
  } catch (e) {
    if (id === run) {
      say(el('status'), e.message, 'error');
      el('posting-url').focus();
    }
  } finally {
    if (id === run) busy(false);
  }
}
el('by-link').onsubmit = e => {
  e.preventDefault();
  review({kind: 'link', url: el('posting-url').value.trim()});
};
el('example').onclick = () => review({kind: 'sample'});
function show(r, id) {
  active = r;
  answers = [];
  render(r);
  el('start').hidden = true;
  el('report').hidden = false;
  el('car').focus();
  window.scrollTo(0, 0);
  if (r.focus) readTip(r.focus, el('tip'), id);
  else el('tip').textContent = 'No matching model-specific passage.';
}
const when = s => s ? new Date(s).toLocaleString('en-IE', {dateStyle: 'medium', timeStyle: 'short'}) : '';
async function loadGarage() {
  try {
    const cars = await request('GET', '/api/buyer/cars');
    const ul = el('garage');
    ul.replaceChildren();
    for (const c of cars) {
      const li = item('li', ''), actions = item('div', '');
      const facts = [!c.summary?.includes(String(c.year)) && c.year, c.km != null && `${num(c.km)} km`, c.ask_cents != null && `${eur(c.ask_cents)} asking`].filter(Boolean).join(' · ');
      li.append(item('strong', c.title), item('small', [c.summary, facts].filter(Boolean).join(' — ')), item('small', `Saved ${when(c.updated_at)}${c.sample ? ' · illustrative example' : ''}`));
      actions.className = 'actions';
      actions.append(btn('Open', () => openCar(c.key)));
      if (c.url) actions.append(ext(c.url, 'Posting ↗'));
      actions.append(btn('Delete', () => deleteCar(c.key, c.title), 'quiet'));
      li.append(actions);
      ul.append(li);
    }
    el('garage-empty').hidden = cars.length > 0;
    el('garage-count').textContent = cars.length ? `${cars.length} car${cars.length === 1 ? '' : 's'}` : '';
    el('garage-box').classList.toggle('is-empty', !cars.length);
  } catch (e) {
    say(el('garage-status'), e.message, 'error');
  }
}
async function openCar(key) {
  const id = ++run;
  say(el('garage-status'), 'Opening…', 'busy');
  try {
    const r = await request('GET', `/api/buyer/cars/${encodeURIComponent(key)}`);
    if (id !== run) return;
    say(el('garage-status'), '');
    controller = new AbortController();
    show(r, id);
  } catch (e) {
    say(el('garage-status'), e.message, 'error');
  }
}
async function deleteCar(key, title) {
  if (!confirm(`Delete the saved ${title}, its facts and parts answers?`)) return;
  try {
    await request('DELETE', `/api/buyer/cars/${encodeURIComponent(key)}`);
    say(el('garage-status'), 'Deleted.');
  } catch (e) {
    say(el('garage-status'), e.message, 'error');
  }
  loadGarage();
}
function renderSave(r) {
  const live = !!r.id;
  el('save').hidden = !live;
  el('save').disabled = false;
  el('save').textContent = r.saved ? 'Save again' : 'Save this car';
  say(el('saved-note'), !r.saved ? ' Not saved yet.' : ` Saved ${when(r.saved.updated_at)}.${live ? ' Saving again replaces it with this review.' : ''}`);
}
async function saveCar(r) {
  el('save').disabled = true;
  say(el('saved-note'), 'Saving…', 'busy');
  try {
    const s = await post('/api/buyer/cars', {review: r.id});
    if (active !== r) return false;
    adopt(r, s);
    renderSave(r);
    renderVin(r);
    renderParts(r);
    return true;
  } catch (e) {
    say(el('saved-note'), e.message, 'error');
    el('save').disabled = false;
    return false;
  }
}
el('save').onclick = () => saveCar(active);
// What a saved car's answer replaces in the page's copy of the review.
function adopt(r, s) {
  for (const k of ['saved', 'known_parts', 'part_answers', 'repair_guides', 'manual', 'parts', 'vin', 'facts', 'service']) r[k] = s[k];
}
const VIN_RULE = 'A VIN has 17 letters and digits, never I, O or Q. It is field E on the Zulassungsschein and under the windscreen.';
function renderVin(r) {
  const v = r.vin, d = v?.decoded, note = el('vin-note'), can = !!(r.saved || r.id);
  el('vin').value = v?.value || '';
  el('vin').disabled = el('vin-save').disabled = !can;
  el('vin-save').textContent = r.saved ? 'Save VIN' : 'Save car and VIN';
  note.replaceChildren();
  if (d) {
    note.append(item('small', [v.source === 'buyer' ? 'Entered by you' : 'From the posting', d.maker || `maker code ${d.wmi}`, d.model_year && `model year ${d.model_year}`, `platform ${d.platform}`, `plant ${d.plant}`].filter(Boolean).join(' · ')));
    if (d.model_year && r.year && Math.abs(d.model_year - r.year) > 1) {
      const w = item('p', `The VIN says model year ${d.model_year}, the posting says first registration ${r.year}. Check the Typenschein before you go further.`);
      w.className = 'notice error';
      note.append(w);
    }
  }
  note.append(item('small', !can
    ? 'Review the posting again to save it with a VIN.'
    : !r.saved
      ? 'Saving the VIN also saves this car. The parts assistant and repair guides then use it.'
      : v
        ? `Used by the parts assistant and repair guides.${r.known_parts?.length ? ' Press “Find known parts” again to refit with it.' : ''}`
        : 'Add the VIN so the parts assistant can tell engine, gearbox and model year apart.'));
}
el('vin-form').onsubmit = async e => {
  e.preventDefault();
  const r = active, vin = el('vin').value.replace(/[\s-]/g, '').toUpperCase();
  if (vin && !/^[A-HJ-NPR-Z0-9]{17}$/.test(vin)) {
    el('vin-note').replaceChildren(item('p', ''));
    say(el('vin-note').firstChild, VIN_RULE, 'error');
    el('vin').focus();
    return;
  }
  el('vin-save').disabled = true;
  if (!r.saved && !(r.id && await saveCar(r))) {
    el('vin-save').disabled = false;
    return;
  }
  try {
    const s = await post(`/api/buyer/cars/${encodeURIComponent(r.saved.id)}/vin`, {vin});
    if (active !== r) return;
    adopt(r, s);
    renderVin(r);
    renderFacts(r);
    renderParts(r);
    el('d-vin').value = r.vin?.value || '';
    el('vin-note').prepend(item('strong', vin ? 'VIN saved.' : 'VIN removed.'));
  } catch (e) {
    if (active !== r) return;
    el('vin-note').replaceChildren(item('p', ''));
    say(el('vin-note').firstChild, e.message, 'error');
    el('vin-save').disabled = false;
  }
};
const jumps = [...document.querySelectorAll('.jump a')];
for (const a of jumps) a.onclick = e => {
  e.preventDefault();
  const t = el(a.hash.slice(1));
  if (t.tagName === 'DETAILS') t.open = true;
  t.scrollIntoView({behavior: 'smooth', block: 'start'});
};
const spy = new IntersectionObserver(entries => {
  for (const e of entries.filter(e => e.isIntersecting)) {
    for (const a of jumps) {
      if (a.hash !== '#' + e.target.id) {
        a.removeAttribute('aria-current');
        continue;
      }
      a.setAttribute('aria-current', 'location');
      const nav = a.parentElement;
      if (nav.scrollWidth > nav.clientWidth) nav.scrollTo({left: a.offsetLeft - nav.clientWidth / 3, behavior: 'smooth'});
    }
  }
}, {rootMargin: '-25% 0px -65% 0px'});
for (const a of jumps) spy.observe(el(a.hash.slice(1)));
function partCard(p, extra) {
  const li = item('li', '');
  if (p.image_url) {
    const img = document.createElement('img');
    img.src = p.image_url;
    img.alt = p.part;
    img.loading = 'lazy';
    img.referrerPolicy = 'no-referrer';
    img.onerror = () => img.remove();
    li.append(img);
  }
  const body = item('div', '');
  body.append(item('strong', p.part), item('small', p.job), item('p', `OEM: ${p.oem}`), item('small', `Fits: ${p.fits}${p.label ? ' · ' + p.label : ''}`));
  if (extra) body.append(item('small', extra));
  const links = item('p', '');
  links.className = 'links';
  for (const s of p.sources || []) links.append(ext(s.url, s.name), ' ');
  if (p.manual_url) links.append(ext(p.manual_url, 'Workshop manual'));
  body.append(links);
  li.append(body);
  return li;
}
function listBlock(title, items, lang) {
  const d = item('div', '');
  d.className = 'list-block';
  if (!items?.length) return d;
  const ul = item('ul', '');
  if (lang) ul.lang = lang;
  for (const x of items) ul.append(item('li', x));
  d.append(item('strong', title), ul);
  return d;
}
function fold(cls, open, ...summary) {
  const d = item('details', ''), s = item('summary', '');
  d.className = cls;
  d.open = open;
  s.append(...summary);
  d.append(s);
  return d;
}
function answerCard(a, open) {
  const x = a.answer || {}, n = x.candidates?.length || 0;
  const box = fold('answer', open, item('span', cap(x.part || a.question)), badge(n ? `${n} part number${n === 1 ? '' : 's'}` : 'no number in the table', n ? 'ok' : ''));
  box.dataset.key = `answer:${topicKey(a.question)}`;
  box.append(item('small', `Asked “${a.question}” · ${when(a.asked_at)} · ${a.model}`));
  for (const [label, text] of [['VIN', x.vin], ['Catalogue group', x.catalog_group]]) if (text) box.append(item('p', `${label}: ${text}`));
  if (x.candidates?.length) {
    const ul = item('ul', '');
    ul.className = 'parts';
    for (const c of x.candidates) ul.append(c.part ? partCard(c.part, `Candidate ${c.oem}${c.note ? ' — ' + c.note : ''}`) : item('li', `Candidate ${c.oem}`));
    box.append(ul);
  } else box.append(item('p', 'No number for this part in the parts table. Use the search queries and diagram source below.'));
  if (x.rejected) box.append(item('small', `${x.rejected} number(s) the model offered are not in the parts table and are not shown.`));
  if (x.catalog_candidates?.length) {
    const d = item('div', ''), ul = item('ul', '');
    for (const c of x.catalog_candidates) {
      const li = item('li', `${c.oem} — ${c.product}${c.note ? ' — ' + c.note : ''}`);
      li.append(item('small', `Catalog variant ${c.vehicle_id}: ${c.vehicle}`));
      ul.append(li);
    }
    d.append(item('strong', 'From the parts catalog, not in the parts table'), item('small', 'Unofficial TecDoc-style reference data for the variant shown. The catalog links revisions and related engines to one variant: confirm against the FIN before ordering.'), ul);
    box.append(d);
  }
  if (x.catalog_rejected) box.append(item('small', `${x.catalog_rejected} catalog number(s) were not in that variant's catalog list and are not shown.`));
  if (x.catalog) {
    const d = item('details', '');
    d.append(item('summary', `Parts catalog: ${x.catalog.lookups?.length || 0} lookup(s), ${x.catalog.new_requests} new request(s), ${x.catalog.left_this_month} left this month`));
    if (x.catalog.lookups?.length) d.append(listBlock('Looked up', x.catalog.lookups));
    box.append(d);
  }
  const web = x.web, link = (url, text) => /^https?:\/\//.test(url) ? ext(url, text) : item('span', text);
  if (x.web_candidates?.length) {
    const d = item('div', ''), ul = item('ul', '');
    for (const c of x.web_candidates) {
      const li = item('li', `${c.oem}${c.note ? ' — ' + c.note : ''}: “${c.quote}” `);
      li.append(link(c.url, c.title || new URL(c.url).hostname));
      ul.append(li);
    }
    d.append(item('strong', 'Found on the web, not in the parts table'), item('small', 'Each number is quoted from the page linked. Web pages can be wrong or for another variant: confirm against the FIN before ordering.'), ul);
    box.append(d);
  }
  if (x.web_rejected) box.append(item('small', `${x.web_rejected} web number(s) were not on the page cited and are not shown.`));
  if (web) {
    const d = item('details', ''), ul = item('ul', '');
    for (const p of web.pages || []) { const li = item('li', ''); li.append(link(p.url, p.title || p.url)); ul.append(li); }
    d.append(item('summary', `Web: ${web.searches?.length || 0} search(es), ${web.pages?.length || 0} page(s) read`));
    if (web.note) d.append(item('p', web.note));
    if (web.searches?.length) d.append(listBlock('Searched for', web.searches));
    if (web.pages?.length) d.append(item('strong', 'Pages read'), ul);
    box.append(d);
  }
  box.append(listBlock('What decides the suffix or revision', x.suffix_depends_on), listBlock('Search queries to run yourself', x.search_queries));
  if (x.diagram) box.append(item('p', `Diagram: ${x.diagram}`));
  box.append(listBlock('Confirm before ordering', x.confirm), listBlock('Ask the seller', x.ask_seller_de, 'de'));
  if (x.open_questions) box.append(item('small', `Still unverified: ${x.open_questions}`));
  return box;
}
function picture(src, alt) {
  const a = ext(src, ''), img = document.createElement('img');
  img.src = src;
  img.alt = alt || 'Manual figure';
  img.loading = 'lazy';
  img.referrerPolicy = 'no-referrer';
  img.onerror = () => a.remove();
  a.append(img);
  return a;
}
const videos = (r, topic) => `https://www.youtube.com/results?search_query=${encodeURIComponent(`${r.car || r.title} ${topic} repair`)}`;
const JOB = {
  diy: ['Home job', 'Doable at home with basic hand tools.'],
  workshop: ['Workshop job', 'Plan for a workshop: the manual calls for equipment most driveways lack.'],
};
// The model's call for this buyer's tools: home job, home job after getting a few tools, workshop.
const FOR_YOU = {
  yes: ['Home job with your tools', 'diy'],
  with_more: ['Home job if you get a few tools', 'maybe'],
  no: ['Workshop job for you', 'workshop'],
};
const sameTools = (a, b) => [...a].sort().join('|') === [...b].sort().join('|');
function guideCard(g, open) {
  const x = g.guide || {}, s = x.summary || {}, job = JOB[s.difficulty], fb = s.for_buyer, you = fb && FOR_YOU[fb.verdict];
  const head = you ? badge(you[0], you[1]) : job ? badge(job[0], s.difficulty) : badge(x.pages?.length ? 'manual steps' : 'no manual page');
  const box = fold('guide', open, item('span', cap(g.topic)), head);
  box.dataset.key = `guide:${topicKey(g.topic)}`;
  if (you) {
    const c = item('div', '');
    c.className = `callout ${you[1]}`;
    c.append(item('strong', you[0]));
    if (fb.why) c.append(item('p', fb.why));
    if (fb.to_get?.length) c.append(item('p', `To get: ${fb.to_get.join(', ')}`));
    if (job) c.append(item('small', `The manual’s own judgement: ${job[0].toLowerCase()}${s.difficulty_why ? ' — ' + s.difficulty_why : ''}`));
    if (s.tools?.length) c.append(item('small', `Special tools and parts named: ${s.tools.join(', ')}`));
    const now = toolkit ? [...toolkit.have, ...Object.values(toolkit.custom || {}).flat()] : null;
    c.append(item('small', now && !sameTools(now, fb.tools)
      ? `Judged against your toolkit as it was (${fb.tools.length} tools). It has changed since: check again with your tools.`
      : `Judged by the chat model against your ${fb.tools.length} saved tools.`));
    box.append(c);
  } else if (job) {
    const c = item('div', '');
    c.className = `callout ${s.difficulty}`;
    c.append(item('strong', `${job[0]} — ${job[1]}`));
    if (s.difficulty_why) c.append(item('p', s.difficulty_why));
    if (s.tools?.length) c.append(item('small', `Special tools and parts named: ${s.tools.join(', ')}`));
    c.append(item('small', toolCount(toolkit || {have: []}) ? 'Not yet judged against your tools: check again with your tools.' : 'Add your tools on the start page to see whether you can do this yourself.'));
    box.append(c);
  }
  // Against the buyer's saved toolkit: absent when they had none when the guide was made.
  if (Array.isArray(s.missing_tools) && s.tools?.length) {
    const m = s.missing_tools, note = item('p', m.length
      ? `Not in your toolkit: ${m.join(', ')}.`
      : 'Your toolkit has the special tools this manual names.');
    note.className = m.length ? 'notice' : 'notice ok';
    box.append(note);
  }
  box.append(item('small', `${when(g.asked_at)} · ${g.model}${x.manual?.title ? ' · manual: ' + x.manual.title : ''}`));
  if (s.overview) box.append(item('p', s.overview));
  if (s.matches_car) box.append(item('small', `Manual vs. this car: ${s.matches_car}`));
  if (!job) box.append(listBlock('Special tools and parts named in the manual', s.tools));
  box.append(listBlock('Cautions and torque values', s.cautions));
  if (!x.pages?.length || x.closest) {
    const why = x.reason ? ` The chat model: “${x.reason}”` : '';
    const note = item('p', x.closest
      ? `No page in this manual is for exactly this job, so these are its closest matches by keyword. Check they fit your car before you start.${why}`
      : `No matching procedure in this workshop manual. Try the manual link or the video search below.${why}`);
    note.className = x.closest ? 'notice' : 'notice error';
    box.append(note);
  }
  for (const p of x.pages || []) {
    const sec = item('section', '');
    sec.append(item('h4', p.title || p.path), item('small', p.path));
    const ol = item('ol', '');
    ol.className = 'steps';
    for (const st of p.steps || []) {
      const li = item('li', st.text || '');
      for (const im of st.images || []) li.append(picture(im.src, im.alt));
      ol.append(li);
    }
    sec.append(ol, ext(p.url, 'Open this page in the manual'));
    if (p.courtesy) sec.append(item('small', p.courtesy));
    box.append(sec);
  }
  const links = item('p', '');
  links.className = 'links';
  if (x.youtube) links.append(ext(x.youtube, 'How-to videos on YouTube'), ' ');
  if (x.manual?.url) links.append(ext(x.manual.url, 'Whole workshop manual for this model'));
  if (active?.saved && active.ai) {
    if (x.pages?.length && toolkit && toolCount(toolkit)) links.append(' ', act('Check again with my tools', () => partsCall('/repair/check', {topic: g.topic}, `Asking the chat model whether you can do “${g.topic}” with your tools…`, true)));
    links.append(' ', act('Search again', () => repairCall(g.topic, true, true)));
  }
  box.append(links, item('small', 'Steps and figures are the factory manual’s own, read from LEMON Manuals for this lookup. The manual can be for a sister variant; check the line above before you start.'));
  return box;
}
function renderParts(r) {
  const saved = !!r.saved, ready = saved && r.ai;
  el('parts-intro').textContent = [
    r.guide ? `The parts table has ${r.parts} row${r.parts === 1 ? '' : 's'} for this model.` : 'No buying guide matched this car, so the parts table has no rows for it; the assistant can still walk through the playbook.',
    !saved && 'Save this car to use the parts assistant.',
    saved && !r.ai && 'The parts assistant needs the chat model.',
  ].filter(Boolean).join(' ');
  el('manual-link').replaceChildren(...(r.manual ? [ext(r.manual, 'Workshop manual for this model (all topics)')] : []));
  el('fit-parts').disabled = !ready || !r.parts;
  for (const c of el('ask-part').elements) c.disabled = !ready;
  const known = r.known_parts || [], other = r.other_parts || [];
  el('known-parts').replaceChildren(...known.map(p => partCard(p, p.why && `Why: ${p.why}`)));
  el('known-box').hidden = !known.length;
  el('known-summary').textContent = `${known.length} of ${r.parts} parts-table row${r.parts === 1 ? '' : 's'} fit this car`;
  el('other-parts').replaceChildren(...other.map(p => {
    const li = item('li', `${p.part} — ${p.job}`);
    li.append(item('small', `For: ${p.fits}`));
    return li;
  }));
  el('other-box').hidden = !known.length || !other.length;
  el('other-summary').textContent = `${other.length} row${other.length === 1 ? ' is' : 's are'} for other engines or variants`;
  const asked = (r.part_answers || []).slice().reverse(), guides = (r.repair_guides || []).slice().reverse();
  el('answers-title').hidden = !asked.length;
  el('guides-title').hidden = !guides.length;
  el('part-answers').replaceChildren(...asked.map((a, i) => {
    const card = answerCard(a, i === 0 && !hasGuide(r, a.question));
    const links = item('p', '');
    links.className = 'links';
    if (ready && r.manual && !hasGuide(r, a.question)) {
      links.append(act('Step-by-step from the workshop manual', () => repairCall(a.question, false, true)));
    }
    links.append(' ', ext(videos(r, a.question), 'How-to videos'));
    card.append(links);
    return card;
  }));
  el('repair-guides').replaceChildren(...guides.map((g, i) => guideCard(g, i === 0)));
  renderService(r);
}
// First service: one box per task. Checks are answered by looking, interval tasks by when
// they were last done; a task to do links its parts, a how-to video and the manual guide.
const SERVICE_STATE = {
  open: ['Not checked', ''],
  done: ['Done ✓', 'ok'],
  todo: ['To do', 'workshop'],
  workshop: ['Workshop check', 'maybe'],
  find_out: ['Find out first', 'maybe'],
  na: ['Not applicable', ''],
};
const openTasks = new Set();
function partNumbers(a) {
  const x = a?.answer || {};
  return [
    ...(x.candidates || []).map(c => `${c.oem}${c.part?.part ? ' (' + c.part.part + ')' : ''}`),
    ...(x.catalog_candidates || []).map(c => `${c.oem} (${c.product}, catalogue)`),
    ...(x.web_candidates || []).map(c => `${c.oem} (web)`),
  ];
}
function guideFor(r, topic) {
  return (r.repair_guides || []).slice().reverse().find(g => topicKey(g.topic) === topicKey(topic));
}
function jobOf(g) {
  const s = g?.guide?.summary || {}, fb = s.for_buyer;
  if (fb && FOR_YOU[fb.verdict]) return FOR_YOU[fb.verdict];
  return JOB[s.difficulty] ? [JOB[s.difficulty][0], s.difficulty] : null;
}
async function serviceCall(body) {
  const r = active;
  try {
    const s = await post(`/api/buyer/cars/${encodeURIComponent(r.saved.id)}/service`, body);
    if (active === r) adopt(r, s);
  } finally {
    if (active === r) renderParts(r);
  }
}
function serviceTask(r, t) {
  const [label, kind] = SERVICE_STATE[t.state] || SERVICE_STATE.open;
  const box = fold('svc-task', openTasks.has(t.id), item('span', t.title), badge(label, kind));
  box.dataset.key = `svc:${t.id}`;
  box.ontoggle = () => box.open ? openTasks.add(t.id) : openTasks.delete(t.id);
  if (t.note) {
    const n = item('p', t.note);
    n.className = `svc-note ${t.state}`;
    box.append(n);
  }
  box.append(listBlock(t.kind === 'check' ? 'How to check' : 'When it is due', t.how));
  const ready = !!r.saved;
  const answer = (status, extra = {}) => serviceCall({task: t.id, status, ...extra});
  const row = item('div', '');
  row.className = 'svc-answer';
  const pick = (text, status, cls = 'secondary') => {
    const b = act(text, () => answer(status));
    b.className = `${cls}${t.answer?.status === status ? ' chosen' : ''}`;
    b.disabled = !ready;
    return b;
  };
  if (t.kind === 'check') {
    row.append(pick('Good', 'good'), pick('Needs work', 'needs'), pick('Not sure', 'unsure'), pick('Not applicable', 'na'));
  } else {
    const km = document.createElement('input'), date = document.createElement('input');
    km.type = 'number'; km.min = '0'; km.max = '2000000'; km.placeholder = 'km'; km.value = t.answer?.km ?? '';
    km.setAttribute('aria-label', `${t.title}: last done at km`);
    date.type = 'month'; date.value = t.answer?.date || '';
    date.setAttribute('aria-label', `${t.title}: last done in month`);
    const save = act('Save when it was done', () => answer('done', {km: km.value ? Number(km.value) : null, date: date.value || null}));
    save.disabled = !ready;
    const when = item('div', '');
    when.className = 'svc-when';
    when.append(item('span', 'Last done at'), km, item('span', 'km, in'), date, save);
    row.append(when, pick("Don't know", 'unknown'), pick('Never done', 'never'), pick('Not applicable', 'na'));
  }
  if (t.answer) {
    const clear = act('Clear answer', () => answer('clear'));
    clear.className = 'link';
    row.append(clear);
  }
  box.append(row);
  if (t.state === 'todo' || t.state === 'workshop' || t.state === 'find_out') {
    const need = item('div', '');
    need.className = 'svc-need';
    need.append(item('strong', 'What you need'));
    if (t.parts) {
      const a = (r.part_answers || []).slice().reverse().find(x => topicKey(x.question) === topicKey(t.parts));
      const nums = partNumbers(a);
      if (a) need.append(item('p', nums.length ? `Parts: ${nums.join(' · ')}` : 'Parts: no confirmed number yet; see the parts answer below for what decides it.'));
      else if (r.ai) {
        const b = act('Find the parts', () => partsCall('/parts/ask', {question: t.parts}, `Looking up the parts for “${t.title}”…`, true));
        b.className = 'secondary';
        b.disabled = !ready;
        need.append(b);
      }
    }
    const links = item('p', '');
    links.className = 'links';
    links.append(ext(videos(r, t.video), 'How-to videos'));
    if (t.manual && r.manual) {
      const g = guideFor(r, t.manual), job = jobOf(g);
      if (g) {
        links.append(' ', btn('Open the step-by-step guide', () => {
          const card = document.querySelector(`[data-key="${CSS.escape('guide:' + topicKey(g.topic))}"]`);
          if (card) { card.open = true; card.scrollIntoView({behavior: 'smooth', block: 'start'}); }
        }));
        if (job) links.append(' ', badge(job[0], job[1]));
      } else if (r.ai && ready) {
        links.append(' ', act('Step-by-step from the workshop manual', () => repairCall(t.manual, false, true)));
      }
    }
    need.append(links);
    box.append(need);
  }
  return box;
}
function renderService(r) {
  const sv = r.service, box = el('service-tasks');
  if (!r.saved || !sv) {
    el('service-intro').textContent = 'Save this car to plan its first service: what to check, what is due, and the parts and guides for each job.';
    el('service-summary').replaceChildren();
    box.replaceChildren();
    return;
  }
  el('service-intro').textContent = 'One box per job. Check what you can see; for the rest, enter when it was last done from the service book. Anything to do gets its parts, a how-to video and the manual steps.';
  const tasks = sv.tasks, count = s => tasks.filter(t => t.state === s).length;
  const answered = tasks.filter(t => t.state !== 'open').length, todo = tasks.filter(t => t.state === 'todo');
  const sum = item('div', '');
  sum.className = 'svc-summary';
  sum.append(item('strong', `${answered} of ${tasks.length} answered · ${todo.length} to do · ${count('workshop')} for a workshop look · ${count('find_out')} to find out`));
  if (todo.length) {
    const ul = item('ul', '');
    for (const t of todo) {
      const a = t.parts && (r.part_answers || []).slice().reverse().find(x => topicKey(x.question) === topicKey(t.parts));
      const nums = partNumbers(a), job = t.manual && jobOf(guideFor(r, t.manual));
      const li = item('li', `${t.title}${nums.length ? ': ' + nums.join(' · ') : t.parts ? ': parts not looked up yet' : ''}`);
      if (job) li.append(' ', badge(job[0], job[1]));
      ul.append(li);
    }
    sum.append(item('p', 'Your to-do and parts list:'), ul);
  }
  el('service-summary').replaceChildren(sum);
  box.replaceChildren(...tasks.map(t => serviceTask(r, t)));
}
async function partsCall(path, body, waiting, quiet = false) {
  const r = active;
  say(el('parts-status'), waiting, 'busy');
  el('fit-parts').disabled = true;
  for (const c of el('ask-part').elements) c.disabled = true;
  try {
    const s = await post(`/api/buyer/cars/${encodeURIComponent(r.saved.id)}${path}`, body);
    if (active !== r) return;
    adopt(r, s);
    say(el('parts-status'), '');
    return true;
  } catch (e) {
    if (active === r) {
      say(el('parts-status'), quiet ? '' : e.message, quiet ? undefined : 'error');
      if (quiet) throw e;
    }
  } finally {
    if (active === r) renderParts(r);
  }
}
// Saves the car first when needed: a repair guide belongs to a saved car.
// One guide per part or problem: the same topic (ignoring case, spacing and end punctuation).
const topicKey = t => t.split(/\s+/).join(' ').replace(/[.!?:;,]+$/, '').trim().toLowerCase();
const hasGuide = (r, topic) => (r.repair_guides || []).some(g => topicKey(g.topic) === topicKey(topic));
async function repairCall(topic, again = false, quiet = false) {
  const r = active;
  if (!again && hasGuide(r, topic)) {
    // Asking for a guide that exists means showing it: open it and move to it.
    const card = document.querySelector(`[data-key="${CSS.escape('guide:' + topicKey(topic))}"]`);
    if (card) {
      card.open = true;
      card.scrollIntoView({behavior: 'smooth', block: 'start'});
    }
    return true;
  }
  if (!r.saved && !(r.id && await saveCar(r))) return;
  const what = again ? `Searching the workshop manual again for “${topic}”` : `Finding “${topic}” in the workshop manual`;
  return partsCall('/repair', {topic, again}, `${what} and building the steps. A self-hosted model can take a few minutes…`, quiet);
}
el('fit-parts').onclick = () => partsCall('/parts', {}, 'Asking your chat model which parts-table rows fit this car. A self-hosted model can take a few minutes…');
el('ask-part').onsubmit = async e => {
  e.preventDefault();
  const q = el('part-question').value.trim();
  if (!await partsCall('/parts/ask', {question: q}, `Working through the parts playbook for “${q}”. A self-hosted model can take a few minutes…`)) return;
  el('ask-part').reset();
  if (active.manual) await repairCall(q);
};
loadGarage();

// Your tools: three kits to tick, your own additions per kit, and tools found in a photo.
let toolkit, toolSave = Promise.resolve();
const openKits = new Set(['basic']);
async function loadToolkit() {
  try {
    toolkit = await request('GET', '/api/buyer/toolkit');
    renderToolkit();
  } catch {
    el('toolkit').hidden = true;
  }
}
function toolCount(t) {
  return t.have.length + Object.values(t.custom || {}).reduce((n, l) => n + l.length, 0);
}
function check(name, on, change) {
  const lab = item('label', ''), cb = document.createElement('input');
  cb.type = 'checkbox';
  cb.checked = on;
  cb.onchange = () => change(cb.checked);
  lab.append(cb, name);
  return lab;
}
function renderToolkit() {
  const t = toolkit, n = toolCount(t);
  el('toolkit-count').textContent = n ? `${n} tool${n === 1 ? '' : 's'} saved` : 'Nothing ticked yet';
  el('kits').replaceChildren(...t.tiers.map(k => {
    const mine = t.custom[k.id] || [], ticked = k.tools.filter(x => t.have.includes(x)).length;
    const box = document.createElement('details');
    box.className = 'kit';
    box.open = openKits.has(k.id);
    box.ontoggle = () => box.open ? openKits.add(k.id) : openKits.delete(k.id);
    const sum = item('summary', '');
    sum.append(item('strong', k.title), item('small', `${ticked + mine.length} of ${k.tools.length + mine.length}`));
    const whole = ticked === k.tools.length;
    const all = btn(whole ? 'Untick this kit' : 'I have this whole kit', () => {
      t.have = whole ? t.have.filter(x => !k.tools.includes(x)) : [...new Set([...t.have, ...k.tools])];
      saveToolkit();
    });
    all.className = 'secondary whole';
    const ul = item('ul', '');
    for (const name of k.tools) {
      const li = item('li', '');
      li.append(check(name, t.have.includes(name), on => {
        t.have = on ? [...t.have, name] : t.have.filter(x => x !== name);
        saveToolkit();
      }));
      ul.append(li);
    }
    for (const name of mine) {
      const li = item('li', ''), lab = item('label', name);
      li.className = 'mine';
      const rm = btn('✕', () => {
        t.custom[k.id] = mine.filter(x => x !== name);
        saveToolkit();
      });
      rm.setAttribute('aria-label', `Remove ${name}`);
      rm.title = 'Remove';
      lab.append(rm);
      li.append(lab);
      ul.append(li);
    }
    const form = document.createElement('form'), input = document.createElement('input'), add = item('button', 'Add');
    input.placeholder = 'Add more tools, e.g. brake cleaner spray';
    input.maxLength = 60;
    input.setAttribute('aria-label', `Add a tool to ${k.title}`);
    add.type = 'submit';
    add.className = 'secondary';
    form.append(input, add);
    form.onsubmit = e => {
      e.preventDefault();
      const v = input.value.trim();
      if (v.length >= 2) addTools([{name: v, kit: k.id}]);
    };
    box.append(sum, item('p', k.blurb), all, ul, form);
    return box;
  }));
  el('tool-photo').closest('.photo-row').hidden = !t.photo;
  el('photo-note').textContent = t.photo ? `The photo goes to ${t.photo} once to recognise the tools and is not stored.` : '';
}
// Catalogue tools are ticked; others are added to their kit's own list.
function addTools(list) {
  const t = toolkit;
  for (const f of list) {
    const known = t.tiers.flatMap(k => k.tools).find(x => x.toLowerCase() === f.name.toLowerCase());
    if (known) {
      if (!t.have.includes(known)) t.have.push(known);
    } else {
      const mine = t.custom[f.kit] ||= [];
      if (!mine.some(x => x.toLowerCase() === f.name.toLowerCase())) mine.push(f.name);
    }
    openKits.add(f.kit);
  }
  saveToolkit();
}
function saveToolkit() {
  renderToolkit();
  const body = {have: toolkit.have, custom: toolkit.custom};
  toolSave = toolSave.then(async () => {
    try {
      toolkit = await request('PUT', '/api/buyer/toolkit', body);
      renderToolkit();
      say(el('toolkit-status'), 'Saved. Repair guides will use your toolkit.');
    } catch (e) {
      say(el('toolkit-status'), e.message, 'error');
    }
  });
}
// Phone photos are large: send a JPEG at most 1600 px on its longer side.
async function shrink(file) {
  try {
    const bmp = await createImageBitmap(file);
    const scale = Math.min(1, 1600 / Math.max(bmp.width, bmp.height));
    const c = document.createElement('canvas');
    c.width = Math.round(bmp.width * scale);
    c.height = Math.round(bmp.height * scale);
    c.getContext('2d').drawImage(bmp, 0, 0, c.width, c.height);
    return await new Promise(res => c.toBlob(b => res(b || file), 'image/jpeg', 0.85));
  } catch {
    return file;
  }
}
el('tool-photo').onchange = async e => {
  const file = e.target.files[0];
  e.target.value = '';
  if (!file) return;
  el('photo-found').hidden = true;
  say(el('toolkit-status'), `Looking for tools in the photo with ${toolkit.photo}…`, 'busy');
  try {
    const blob = await shrink(file);
    const r = await fetch('/api/buyer/toolkit/photo', {method: 'POST', headers: {'Content-Type': blob.type || 'application/octet-stream'}, body: blob});
    const s = await r.json().catch(() => ({}));
    if (!r.ok) throw Error(s.error || 'The photo could not be read. Please try again.');
    showFound(s.found || []);
    say(el('toolkit-status'), s.found?.length ? '' : 'No tools recognised in this photo. Try a closer, brighter photo, or add them by name.');
  } catch (err) {
    say(el('toolkit-status'), err.message, 'error');
  }
};
function showFound(found) {
  const box = el('photo-found');
  if (!found.length) {
    box.hidden = true;
    return;
  }
  const ul = item('ul', ''), picks = [];
  for (const f of found) {
    const li = item('li', ''), kit = toolkit.tiers.find(k => k.id === f.kit);
    const lab = check(f.name, true, () => {});
    picks.push([lab.querySelector('input'), f]);
    lab.append(item('small', `${kit ? kit.title.split(':')[0] : f.kit}${f.known ? '' : ' · new'}`));
    li.append(lab);
    ul.append(li);
  }
  const add = btn('Add the ticked tools', () => {
    addTools(picks.filter(([cb]) => cb.checked).map(([, f]) => f));
    box.hidden = true;
  });
  const drop = btn('Discard', () => { box.hidden = true; });
  drop.className = 'secondary';
  box.replaceChildren(item('strong', `Found ${found.length} tool${found.length === 1 ? '' : 's'}: untick any that are wrong`), ul, add, drop);
  box.hidden = false;
}
loadToolkit();
function render(r) {
  el('kind').textContent = r.sample ? 'Illustrative listing' : 'Your listing';
  el('car').textContent = r.title;
  el('specs').textContent = [r.year && `First registered ${r.year}`, r.km != null && `${num(r.km)} km`, r.ask_cents != null && `${eur(r.ask_cents)} asking`].filter(Boolean).join(' · ') || 'No clear registration, mileage or asking price found.';
  el('next').textContent = r.next;
  const m = r.market, d = r.difference_cents;
  el('price').textContent = d == null
    ? r.price_note
    : d === 0
      ? `The seller is asking the same as the middle asking price for this group: ${eur(r.ask_cents)}.`
      : `The seller wants ${eur(r.ask_cents)}. That’s ${eur(Math.abs(d))} ${d>0?'more':'less'} than the middle asking price in the guide (${eur(100*m.median)}).`;
  const basis = el('basis');
  basis.replaceChildren();
  if (m) {
    const yearOnly = m.basis === 'registration_year', detail = item('details', '');
    detail.append(
      item('summary', 'Where did that comparison come from?'),
      item('p', `${m.n} cars first registered ${m.year_group}, ${m.km_group.toLowerCase()}. ${m.median==null?'No reliable range for this group.':`Half the asking prices were between ${eur(100*m.low)} and ${eur(100*m.high)}.`} ${yearOnly?'The year table does not match mileage.':'The guide groups by year and mileage.'} Engine, trim and condition are not matched. These are advertised prices, not what buyers paid. This is not a suggested discount.`),
      cite(m.source, 'Open the guide’s market table'));
    basis.append(item('small', `Austrian guide snapshot · ${m.date}${yearOnly?' · year only, all mileages':''}${m.stale?' · possibly out of date':''}${m.n<10?' · small sample':''}`), detail);
  } else basis.append(item('small', 'No price estimate or invented comparable cars.'));
  el('message').textContent = r.seller_message;
  el('copied').textContent = '';
  el('research').open = false;
  el('reader').textContent = r.reader;
  el('raw').textContent = r.listing;
  renderFacts(r);
  renderApplies(r);
  renderNotes(r);
  say(el('tip'), '');
  const src = el('posting-source');
  src.replaceChildren();
  if (r.posting) {
    src.append(
      item('small', `${r.posting.method}${r.posting.read_at?' · read '+r.posting.read_at:''} · ${r.posting.published?'posted '+r.posting.published:'posting date unknown'}${r.posting.possibly_stale?' · possibly out of date':''}`),
      cite(r.posting.url, 'Open the submitted posting'));
  }
  initDraft(r);
  startChecklist();
  updateNote();
  renderSave(r);
  renderVin(r);
  renderParts(r);
  say(el('parts-status'), '');
}
function renderFacts(r) {
  const dl = document.createElement('dl');
  dl.className = 'facts';
  for (const f of (r.facts || []).filter(f => f.label === 'sourced' || f.label === 'buyer')) {
    const dd = item('dd', f.value);
    dd.append(item('small', f.label === 'buyer' ? 'entered by you' : `“${f.quote}”`));
    dl.append(item('dt', cap(f.field.replaceAll('_', ' '))), dd);
  }
  el('facts').replaceChildren(dl);
}
// The parts of the owner's research this review cites, one link per section.
function renderNotes(r) {
  const used = [...new Set([...r.applies, ...r.checks, r.market].filter(x => x?.source).map(x => x.source.split('#')[0]))];
  const ul = item('ul', '');
  ul.className = 'source-list';
  for (const s of used) {
    const li = item('li', '');
    li.append(cite(s, cap(s.split('/').pop().replaceAll('-', ' '))));
    ul.append(li);
  }
  el('notes').replaceChildren(
    item('p', used.length ? 'This review cites these sections of the buying guide for this model.' : 'No buying guide matched this car, so no model research was used.'),
    ...(used.length ? [ul] : []),
    item('small', 'Owner-supplied research, not a workshop diagnosis.'));
}
function renderApplies(r) {
  const box = el('applies');
  box.replaceChildren();
  if (r.match_reason) box.append(item('small', `${r.guide ? 'Guide match' : 'No guide matched'}: ${r.match_reason}`));
  if (!r.applies.length) {
    box.append(item('p', r.applies_note || (r.guide ? 'The model found no known fault or walk-away row in the guide that applies to this car.' : 'No guide covers this car, so no known faults are listed.')));
    return;
  }
  for (const a of r.applies) {
    const d = fold('finding', false, item('span', a.title), badge(a.kind === 'verdict' ? 'walk-away check' : 'known fault', a.kind === 'verdict' ? 'workshop' : ''));
    if (a.addressed) d.querySelector('summary').append(badge('posting mentions it', 'ok'));
    d.append(item('p', a.detail));
    if (a.label) d.append(item('small', a.label));
    if (a.addressed) d.append(item('small', `The posting mentions: “${a.addressed}”. Ask for the invoice.`));
    d.append(cite(a.source, 'Source in the buying guide'));
    box.append(d);
  }
  box.append(item('small', 'Chosen by the chat model from the guide for this engine, gearbox and year. A guide finding is a risk to check, not a fault in this car. Open one for details.'));
}
el('copy').onclick = async () => {
  try {
    await navigator.clipboard.writeText(active.seller_message);
    el('copied').textContent = 'Copied. Nothing was sent.';
  } catch {
    const range = document.createRange();
    range.selectNodeContents(el('message'));
    const selection = window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    el('copied').textContent = 'Message selected. Use your device’s Copy action.';
  }
};
function updateNote() {
  const r = active;
  if (!r) return;
  const m = r.market;
  const lines = ['VIEWING NOTE · AUSTRIA', r.sample ? 'Illustrative listing (not a real advert)' : 'Buyer-submitted listing', el('specs').textContent, '', r.next, el('price').textContent, 'Asking prices, not sale prices. Not an offer or a diagnosis.'];
  if (r.posting) lines.push(`${r.posting.method}: ${r.posting.url}${r.posting.read_at?' · read '+r.posting.read_at:''}`);
  if (m) lines.push(`${m.year_group}; ${m.km_group}; ${m.n} cars; snapshot ${m.date}${m.stale?' · possibly out of date':''}`, new URL(m.source, location.href).href);
  if (r.applies.length) {
    lines.push('', 'KNOWN RISKS FOR THIS CAR (from the guide)');
    r.applies.forEach(a => lines.push(`- ${a.title} — ${a.detail}${a.addressed?' · posting: '+a.addressed:''}`, new URL(a.source, location.href).href));
  }
  lines.push('', 'GERMAN MESSAGE (draft, not sent)', r.seller_message, '', 'VIEWING CHECKS');
  r.checks.forEach((c, i) => lines.push(`${i+1}. ${c.title} — ${answers[i]||'Not checked'}`, c.action, new URL(c.source, location.href).href));
  if (!r.checks.length) lines.push('No supported model checks available.');
  const documented = draftData().defects.filter(v => v.what && v.proof);
  if (documented.length) lines.push('', 'BUYER-DOCUMENTED DEFECTS', ...documented.map(v => `${v.what} — ${v.proof}`));
  if (answers.some(a => a !== 'Looks fine')) lines.push('Ask a mechanic to verify your observations before making an offer.');
  const text = lines.join('\n') + '\n';
  el('note-text').textContent = text;
  if (noteUrl) URL.revokeObjectURL(noteUrl);
  noteUrl = URL.createObjectURL(new Blob([text], {type: 'text/plain;charset=utf-8'}));
  el('download').href = noteUrl;
  draftChanged();
}
async function readTip(focus, out, id) {
  say(out, active?.ai ? 'Finding a source-backed answer with your configured models…' : 'Reading the local research…', 'busy');
  try {
    const a = await post('/api/buyer/tip', {topic: focus, guide: active.guide, car: active.car}, controller.signal);
    if (id !== run) return;
    say(out, '');
    out.replaceChildren(item('small', a.method || 'Research'), item('span', a.quote || a.reason));
    if (a.source) out.append(' ', cite(a.source));
  } catch (e) {
    // Boxed but not scrolled to: the tip loads while the buyer reads the top of the review.
    if (id === run) {
      say(out, e.message);
      out.classList.add('notice', 'error');
    }
  }
}
function startChecklist() {
  const p = el('inspection');
  p.replaceChildren();
  const cs = active.checks;
  if (!cs.length) {
    p.append(item('p', 'There are no model-specific checks available from this guide for this listing.'));
    return;
  }
  p.append(
    item('p', cs.map(c => c.title).join(' · ')),
    btn('Start viewing checks', () => step(0)),
    item('small', 'Only record what you actually observe. This quick checklist lasts until you leave the page.'));
}
function step(i) {
  const c = active.checks[i], p = el('inspection');
  p.replaceChildren(item('small', `Check ${i+1} of ${active.checks.length}`), item('h3', c.title), item('p', c.action), cite(c.source, 'Why check this?'), item('br', ''));
  for (const label of ['Looks fine', 'Not sure', 'Concern']) p.append(btn(label, () => {
    answers[i] = label;
    updateNote();
    if (i + 1 < active.checks.length) step(i + 1);
    else finish();
  }));
}
function finish() {
  const p = el('inspection'), r = active;
  const open = answers.some(a => a !== 'Looks fine');
  p.replaceChildren(
    item('h3', open ? 'Get this checked before making an offer.' : 'No concern recorded in these checks.'),
    item('p', open ? 'Your answers flag something to verify, not a confirmed repair. Ask a mechanic to inspect it and quote the work.' : 'These checks do not replace a professional inspection. The market comparison is a starting point, not a guaranteed sale price.'));
  const ul = item('ul', '');
  answers.forEach((v, i) => {
    const c = r.checks[i], li = item('li', `${c.title}: ${v}`);
    if (v === 'Concern' && !dealer(r)) li.append(' ', btn('Document verified defect', () => documentFinding(li, i)));
    if (v !== 'Looks fine') {
      const topic = () => {
        const row = el('defects').querySelector(`[data-check="${i}"]`);
        const what = row?.querySelector('.defect')?.value.trim();
        // The check's title names the job; its bad-result text only adds noise to a manual search.
        return what || c.title;
      };
      const label = !r.saved ? 'Save car and get a repair guide' : hasGuide(r, topic()) ? 'Show repair guide' : 'Repair guide';
      if (r.ai && r.manual && (r.saved || r.id)) li.append(' ', act(label, () => repairCall(topic(), false, true)));
      li.append(' ', ext(videos(r, `${c.title.split(':')[0]} ${c.bad_result || ''}`), 'How-to videos'));
    }
    ul.append(li);
  });
  p.append(ul);
  p.append(item('br', ''), btn('Redo viewing checks', () => {
    answers = [];
    updateNote();
    step(0);
  }));
}
function documentFinding(li, i) {
  const existing = el('defects').querySelector(`[data-check="${i}"]`);
  if (existing) {
    el('draft').open = true;
    existing.querySelector('input').focus();
    return;
  }
  if (el('defects').children.length >= 8) {
    li.append(item('small', 'The draft already has eight entries. Review them before adding another.'));
    return;
  }
  const form = document.createElement('form');
  li.querySelector('button').hidden = true;
  const values = [];
  for (const [text, max] of [['What defect was verified?', 120], ['Which report, invoice or inspection confirms it?', 110]]) {
    const label = item('label', text), input = document.createElement('input');
    input.required = true;
    input.maxLength = max;
    label.append(input);
    form.append(label);
    values.push(input);
  }
  const save = item('button', 'Keep in note and draft');
  save.type = 'submit';
  form.append(save, btn('Keep only as a concern', () => {
    form.remove();
    li.querySelector('button').hidden = false;
  }));
  form.onsubmit = e => {
    e.preventDefault();
    const [what, proof] = values.map(v => v.value.trim());
    if (!what || !proof) return;
    const row = addDefect(what, proof, i);
    if (row) {
      form.remove();
      li.querySelector('button').hidden = false;
      li.querySelector('button').textContent = 'Review documented defect';
    }
  };
  li.append(form);
  values[0].focus();
}