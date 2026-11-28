const $ = id => document.getElementById(id);
function node(tag, text) {
  const el = document.createElement(tag);
  el.textContent = text;
  return el;
}
async function request(path, data) {
  const options = data === undefined ? {} : {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(data)};
  const response = await fetch(path, options);
  if (!response.ok) {
    const body = await response.json().catch(() => ({}));
    throw Error(body.error || `Request failed (${response.status})`);
  }
  return response.json();
}
const configuration = request('/api/status');
configuration.then(s => {
  const k = s.knowledge || {};
  $('status').textContent = `Chat: ${s.model || 'not configured'} · Embeddings: ${s.embedding_model || 'not configured'} · ${s.retrieval} · Knowledge base: ${k.guides ?? 0} guides, ${k.chunks ?? 0} passages, vectors ${k.embedding || 'off'} (${k.embedded ?? 0}/${k.chunks ?? 0}).`;
  if (s.model) return;
  for (const b of document.querySelectorAll('#model-test, #extract [type=submit], #ask [type=submit], #save-car button')) {
    b.disabled = true;
    b.title = 'Needs a chat model: set LLM_BASE_URL and BASE_MODEL in .env and restart.';
  }
  $('model-result').textContent = 'No chat model configured. Research guides, fictional examples and saved cars still work; AI actions are disabled.';
}).catch(e => { $('status').textContent = e.message; });
$('model-test').onclick=async()=>{
  const b=$('model-test'),out=$('model-result');b.disabled=true;out.textContent='Testing retrieval and a cited chat answer…';
  try {const r=await request('/api/models/check',{});out.textContent=r.ok?`Passed: ${r.model} + ${r.embedding_model} (${r.dimensions} dimensions). ${r.answer.quote}`:r.reason;}
  catch(e){out.textContent=e.message;}finally{b.disabled=false;}
};

function submit(formId, outputId, work) {
  const form = $(formId), out = $(outputId);
  form.addEventListener('submit', async event => {
    event.preventDefault();
    const button = form.querySelector('[type=submit]');
    button.disabled = true;
    out.classList.remove('error');
    out.textContent = 'Working…';
    try { await work(out); }
    catch (err) { out.classList.add('error'); out.textContent = err.message; }
    finally { button.disabled = false; }
  });
}
function disclosure(title, css) {
  const details = node('details', '');
  details.append(node('summary', title));
  if (css) details.className = css;
  return details;
}
function sourceLink(title, path) {
  const link = node('a', title);
  link.href = path; link.target = '_blank'; link.rel = 'noopener';
  return link;
}
function modelChecks(coverage) {
  const section = node('section', ''); section.className = 'draft';
  section.append(node('h3', 'Model-specific viewing checks'));
  if (coverage?.label !== 'sourced') {
    section.append(node('p', `Unknown — ${coverage?.reason || 'This inspection uses the original generic checklist.'}`));
    return section;
  }
  section.append(node('strong', coverage.vehicle), node('small', 'A guide to this model, not a diagnosis of this car. It does not supply repair prices.'));
  const list = node('ol', '');
  for (const card of coverage.checks) {
    const item = node('li', ''); item.append(node('strong', card.part), node('p', card.prompt));
    const details = disclosure('Evidence and German check');
    const german = node('p', card.prompt_de); german.lang = 'de';
    details.append(german, node('p', `DE: “${card.term_de}” · EN: ${card.term_en}`),
      sourceLink(`${coverage.source.title} · p. ${card.page} · sourced`, `${coverage.source.url}#page=${card.page}`),
      node('small', `Source checked ${coverage.source.checked}`));
    item.append(details); list.append(item);
  }
  section.append(list); return section;
}
function draftBlock(questions) {
  const section = node('section', ''); section.className = 'draft';
  section.append(node('h3', 'Questions for this seller'));
  if (!questions.length) {
    section.append(node('p', 'No follow-up draft: the reader found quotes for all listing fields.'));
    return section;
  }
  section.append(node('small', 'Drafted from fields without a usable quote. Check the listing before you send anything.'));
  const list = node('ol', ''); list.lang = 'de';
  for (const q of questions) list.append(node('li', q.question_de));
  const copy = node('button', 'Copy German questions'); copy.type = 'button'; copy.className = 'secondary';
  const message = node('small', ''); message.setAttribute('role','status');
  copy.onclick = async () => {
    try { await navigator.clipboard.writeText(questions.map(q => q.question_de).join('\n')); message.textContent = 'Copied. Nothing was sent.'; }
    catch { message.textContent = 'Clipboard unavailable. Select the questions above and copy them manually.'; }
  };
  section.append(list, copy, message);
  return section;
}
const listingChanged = 'Listing edited. Extract again to update the facts and seller questions.';
$('listing').addEventListener('input', () => { $('facts').textContent = listingChanged; });
submit('extract', 'facts', async out => {
  const text = $('listing').value, result = await request('/api/listing', {text});
  if (text !== $('listing').value) { out.textContent = listingChanged; return; }
  const fields = [...result.facts].sort((a,b) => Number(b.label === 'sourced') - Number(a.label === 'sourced'));
  const list = node('ul',''), more = disclosure('Show remaining fields'), rest = node('ul','');
  fields.forEach((f,i) => (i < 8 ? list : rest).append(node('li', f.label === 'sourced' ? `${f.field}: ${f.value} · “${f.quote}”` : `${f.field}: unknown`)));
  more.append(rest);
  const source = disclosure('Source: submitted listing', 'source-box'); source.append(node('pre', text));
  out.replaceChildren(node('h3','Listing facts'), list, more, source, modelChecks(result.model_checks), draftBlock(result.seller_questions));
  if (result.preview_id) {
    const form=node('form',''); form.dataset.previewId=result.preview_id;
    const label=node('label','Buying mode for this preview'); label.htmlFor='preview-mode';
    const mode=node('select',''); mode.id='preview-mode'; mode.name='mode'; mode.required=true;
    for (const [name,val] of [['Choose a mode',''],['Daily','daily'],['Mod','mod']]) mode.add(new Option(name,val));
    const save=node('button','Save this preview'); save.type='submit';
    form.append(label,mode,' ',save,node('small','Keeps the eligible quotes and these guide checks without another AI call. Available for up to 15 minutes.'));out.append(form);
  }
});

let topics = [];
function showTopics() {
  const lang = $('lang').value, box = $('topics'); box.replaceChildren();
  const more = disclosure('Show more guides');
  for (const [i, topic] of topics.entries()) {
    const detail = disclosure(topic.title, 'note'), note = node('p', topic.note[lang]); note.lang = lang;
    detail.append(note);
    if (lang === 'de') {
      const translation = disclosure('English translation'); translation.append(node('p', topic.note.en)); detail.append(translation);
    }
    detail.append(sourceLink('Open the guide', topic.source));
    const example = node('button','Use example question'); example.type = 'button';
    example.onclick = () => {
      $('ask-notes').open = true; $('question').value = topic.example[lang]; $('question').focus();
      $('answer').textContent = 'Example selected. Choose Find research answer to send it.';
    };
    detail.append(example); (i < 3 ? box : more).append(detail);
  }
  if (topics.length > 3) box.append(more);
}
request('/api/guide/topics').then(data => { topics = data; showTopics(); }).catch(err => { $('topics').textContent = err.message; });
$('lang').addEventListener('change', () => {
  if (topics.length) showTopics();
  $('answer').textContent = 'Choose Find research answer to search in this language.';
});
$('question').addEventListener('input', () => { $('answer').textContent = 'Question edited. Submit to search the research.'; });
submit('ask', 'answer', async out => {
  const question = $('question').value, language = $('lang').value;
  const result = await request('/api/ask', {question, language});
  if (question !== $('question').value || language !== $('lang').value) return;
  const a = result.answer;
  if (a.source && a.quote) {
    const guide = a.source.split('/').slice(0, 3).join('/') + '/';
    const passage = topics.find(t => t.source.startsWith(guide));
    const quote = node('blockquote', a.quote); quote.lang = language;
    out.replaceChildren(node('strong','From the research guides'), quote, sourceLink(`Read source: ${passage?.title || 'research guide'} · ${a.label}`, a.source));
  } else {
    out.replaceChildren(node('strong','Unknown — the research has no supported answer.'), node('p','Try an example question above. For facts about an individual car, use Read the listing.'));
  }
  const trace = disclosure('How this answer was found');
  if (a.reason) trace.append(node('p',a.reason));
  trace.append(node('small', `${result.retrieval} · ${result.retrieved.length} retrieved · ${result.chat_called ? 'chat model called: '+result.model : 'no chat call'}`));
  out.append(trace);
});
