'use strict';
const el=id=>document.getElementById(id);
function item(tag,text){const n=document.createElement(tag);n.textContent=text;return n;}
function cite(path,text='Read the source'){const a=item('a',text);a.href=path;a.target='_blank';a.rel='noopener';return a;}
function btn(text,fn){const b=item('button',text);b.type='button';b.onclick=fn;return b;}
const eur=c=>new Intl.NumberFormat('en-IE',{style:'currency',currency:'EUR',minimumFractionDigits:c%100?2:0,maximumFractionDigits:2}).format(c/100);
const num=n=>n.toLocaleString('en-IE');
async function post(path,body,signal){const r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body),signal});if(!r.ok){const e=await r.json().catch(()=>({}));throw Error(e.error||'The review could not be loaded. Please try again.');}return r.json();}
let active,run=0,controller,answers=[],noteUrl;
function reset(){++run;controller?.abort();busy(false);if(noteUrl){URL.revokeObjectURL(noteUrl);noteUrl=null;}if(active){clearDraft();el('by-link').reset();}el('report').hidden=true;el('start').hidden=false;el('status').textContent='';active=null;el('posting-url').focus();}
el('again').onclick=reset;
el('cancel').onclick=reset;
function busy(on){for(const b of el('start').querySelectorAll('button:not(#cancel)'))b.disabled=on;el('cancel').hidden=!on;}
async function review(input){const id=++run;controller?.abort();controller=new AbortController();busy(true);el('status').textContent='Reading the listing and matching it against the local research…';
  try{const r=await post('/api/buyer/review',input,controller.signal);if(id!==run)return;active=r;answers=[];render(r);el('start').hidden=true;el('report').hidden=false;el('car').focus();window.scrollTo(0,0);
    if(r.focus)readTip(r.focus,el('tip'),id);else el('tip').textContent='No matching model-specific passage.';
  }catch(e){if(id===run){el('status').textContent=e.message;el('posting-url').focus();}}finally{if(id===run)busy(false);}}
el('by-link').onsubmit=e=>{e.preventDefault();review({kind:'link',url:el('posting-url').value.trim()});};
el('example').onclick=()=>review({kind:'sample'});
function render(r){el('kind').textContent=r.sample?'Illustrative listing · buyer review':'Your listing · buyer review';el('car').textContent=r.title;
  el('specs').textContent=[r.year&&`First registered ${r.year}`,r.km!=null&&`${num(r.km)} km`,r.ask_cents!=null&&`${eur(r.ask_cents)} asking`].filter(Boolean).join(' · ')||'No clear registration, mileage or asking price found.';
  el('next').textContent=r.next;const m=r.market,d=r.difference_cents;el('price').textContent=d==null?r.price_note:d===0?`The seller is asking the same as the middle asking price for this group: ${eur(r.ask_cents)}.`:`The seller wants ${eur(r.ask_cents)}. That’s ${eur(Math.abs(d))} ${d>0?'more':'less'} than the middle asking price in the guide (${eur(100*m.median)}).`;
  const basis=el('basis');basis.replaceChildren();if(m){const yearOnly=m.basis==='registration_year',detail=item('details','');detail.append(item('summary','Where did that comparison come from?'),item('p',`${m.n} cars first registered ${m.year_group}, ${m.km_group.toLowerCase()}. ${m.median==null?'No reliable range for this group.':`Half the asking prices were between ${eur(100*m.low)} and ${eur(100*m.high)}.`} ${yearOnly?'The year table does not match mileage.':'The guide groups by year and mileage.'} Engine, trim and condition are not matched. These are advertised prices, not what buyers paid. This is not a suggested discount.`),cite(m.source,'Open the guide’s market table'));basis.append(item('small',`Austrian guide snapshot · ${m.date}${yearOnly?' · year only, all mileages':''}${m.stale?' · possibly out of date':''}${m.n<10?' · small sample':''}`),detail);}else basis.append(item('small','No price estimate or invented comparable cars.'));
  el('message').textContent=r.seller_message;el('copied').textContent='';el('research').open=false;el('reader').textContent=r.reader;el('raw').textContent=r.listing;el('facts').replaceChildren();if(r.facts){for(const f of r.facts.filter(f=>f.quote))el('facts').append(item('small',`${f.field}: ${f.quote}`));}
  el('notes').replaceChildren(item('small','Owner-supplied research, not a workshop diagnosis. Open a source to see its exact section and line.'));el('tip').textContent='';
  const parts=el('parts');parts.replaceChildren();if(r.parts){const out=item('p','');out.setAttribute('role','status');parts.append(btn('How would I confirm a replacement part?',()=>readTip('parts',out,run)),out,item('small','Procedure only. No part number, fitment or diagram has been verified for this car.'));}
  const src=el('posting-source');src.replaceChildren();if(r.posting){src.append(item('small',`${r.posting.method}${r.posting.read_at?' · read '+r.posting.read_at:''} · ${r.posting.fields?.published?'posted '+r.posting.fields.published:'posting date unknown'}${r.posting.possibly_stale?' · possibly out of date':''}`),cite(r.posting.url,'Open the submitted posting'));for(const [k,v] of Object.entries(r.posting.fields||{}))src.append(item('small',`${k}: ${v}`));}
  initDraft(r);startChecklist();updateNote();}
el('copy').onclick=async()=>{try{await navigator.clipboard.writeText(active.seller_message);el('copied').textContent='Copied. Nothing was sent.';}catch{const range=document.createRange();range.selectNodeContents(el('message'));const selection=window.getSelection();selection.removeAllRanges();selection.addRange(range);el('copied').textContent='Message selected. Use your device’s Copy action.';}};
function updateNote(){
  const r=active;if(!r)return;const m=r.market;
  const lines=['VIEWING NOTE · AUSTRIA',r.sample?'Illustrative listing (not a real advert)': 'Buyer-submitted listing',el('specs').textContent,'',r.next,el('price').textContent,'Asking prices, not sale prices. Not an offer or a diagnosis.'];
  if(r.posting)lines.push(`${r.posting.method}: ${r.posting.url}${r.posting.read_at?' · read '+r.posting.read_at:''}`);
  if(m)lines.push(`${m.year_group}; ${m.km_group}; ${m.n} cars; snapshot ${m.date}${m.stale?' · possibly out of date':''}`,new URL(m.source,location.href).href);
  lines.push('','GERMAN MESSAGE (draft, not sent)',r.seller_message,'','VIEWING CHECKS');
  r.checks.forEach((c,i)=>lines.push(`${i+1}. ${c.title} — ${answers[i]||'Not checked'}`,c.action,new URL(c.source,location.href).href));
  if(!r.checks.length)lines.push('No supported model checks available.');
  const documented=draftData().defects.filter(v=>v.what&&v.proof);if(documented.length)lines.push('','BUYER-DOCUMENTED DEFECTS',...documented.map(v=>`${v.what} — ${v.proof}`));
  if(answers.some(a=>a!=='Looks fine'))lines.push('Ask a mechanic to verify your observations before making an offer.');
  const text=lines.join('\n')+'\n';el('note-text').textContent=text;if(noteUrl)URL.revokeObjectURL(noteUrl);noteUrl=URL.createObjectURL(new Blob([text],{type:'text/plain;charset=utf-8'}));el('download').href=noteUrl;draftChanged();
}
async function readTip(focus,out,id){out.textContent=active?.ai?'Finding a source-backed answer with your configured models…':'Reading the local research…';try{const a=await post('/api/buyer/tip',focus==='viewing'?{focus,guide:active.guide}:{focus},controller.signal);if(id!==run)return;out.replaceChildren(item('small',a.method||'Research'),item('span',a.quote||a.reason));if(a.source)out.append(' ',cite(a.source));}catch(e){if(id===run)out.textContent=e.message;}}
function startChecklist(){const p=el('inspection');p.replaceChildren();const cs=active.checks;if(!cs.length){p.append(item('p','There are no model-specific checks available from this guide for this listing.'));return;}p.append(item('p',cs.map(c=>c.title).join(' · ')),btn('Start viewing checks',()=>step(0)),item('small','Only record what you actually observe. This quick checklist lasts until you leave the page.'));}
function step(i){const c=active.checks[i],p=el('inspection');p.replaceChildren(item('small',`Check ${i+1} of ${active.checks.length}`),item('h3',c.title),item('p',c.action),cite(c.source,'Why check this?'),item('br',''));
  for(const label of ['Looks fine','Not sure','Concern'])p.append(btn(label,()=>{answers[i]=label;updateNote();if(i+1<active.checks.length)step(i+1);else finish();}));}
function finish(){const p=el('inspection'),r=active;const open=answers.some(a=>a!=='Looks fine');p.replaceChildren(item('h3',open?'Get this checked before making an offer.':'No concern recorded in these checks.'),item('p',open?'Your answers flag something to verify, not a confirmed repair. Ask a mechanic to inspect it and quote the work.':'These checks do not replace a professional inspection. The market comparison is a starting point, not a guaranteed sale price.'));
  const ul=item('ul','');answers.forEach((v,i)=>{const li=item('li',`${r.checks[i].title}: ${v}`);if(v==='Concern'&&!dealer(r))li.append(' ',btn('Document verified defect',()=>documentFinding(li,i)));ul.append(li);});p.append(ul);
  if(answers[0]==='Concern'&&r.cooling_limit&&r.checks[0].title==='Coolant history'){p.append(item('p',`Only if the guide’s specific case applies (coolant loss on the 2.0 TDI and no thermostat invoice): ${r.cooling_limit.estimate}. This is guide context from German workshops, not an Austrian quote or an automatic discount.`),cite(r.cooling_limit.source,'See the cost and its limits'));}
  p.append(item('br',''),btn('Redo viewing checks',()=>{answers=[];updateNote();step(0);}));}
function documentFinding(li,i){const existing=el('defects').querySelector(`[data-check="${i}"]`);if(existing){el('draft').open=true;existing.querySelector('input').focus();return;}
  if(el('defects').children.length>=8){li.append(item('small','The draft already has eight entries. Review them before adding another.'));return;}
  const form=document.createElement('form');li.querySelector('button').hidden=true;const values=[];
  for(const [text,max] of [['What defect was verified?',120],['Which report, invoice or inspection confirms it?',110]]){const label=item('label',text),input=document.createElement('input');input.required=true;input.maxLength=max;label.append(input);form.append(label);values.push(input);}
  const save=item('button','Keep in note and draft');save.type='submit';form.append(save,btn('Keep only as a concern',()=>{form.remove();li.querySelector('button').hidden=false;}));
  form.onsubmit=e=>{e.preventDefault();const [what,proof]=values.map(v=>v.value.trim());if(!what||!proof)return;const row=addDefect(what,proof,i);if(row){form.remove();li.querySelector('button').hidden=false;li.querySelector('button').textContent='Review documented defect';}};li.append(form);values[0].focus();}