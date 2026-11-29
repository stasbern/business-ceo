'use strict';
// Operates only on a byte-identical publisher blank, retrieved on the buyer's explicit action.
// No request in this module carries vehicle data, private details, a PDF or observations.
const blankSha256 = '006703bb1ccf7908ad980eb57b3b43cf15a002bf1e26c1be95fc7f50611d408f';
const draftInputs = ['make', 'model', 'reg', 'km', 'price', 'vin', 'buyer', 'buyer-address', 'seller', 'seller-address'];
let draftRevision = 0, draftUrl, libraryPromise, draftBusy = false;
function dropPdf() {
  if (draftUrl) URL.revokeObjectURL(draftUrl);
  draftUrl = null;
  el('draft-download').hidden = true;
  el('draft-download').removeAttribute('href');
}
function clearDraft() {
  draftRevision++;
  dropPdf();
  el('draft-form').reset();
  el('defects').replaceChildren();
  el('draft-status').textContent = '';
  el('draft-preview').textContent = '';
  el('open-observations').textContent = '';
  el('draft').open = false;
  el('draft-form').querySelector('details').open = false;
}
function fact(r, field) {
  return r.facts?.find(f => f.field === field && f.label === 'sourced');
}
// Normalized value, checked server-side against a verbatim posting quote.
function sourced(r, field) {
  return fact(r, field)?.value || '';
}
function dealer(r) {
  return sourced(r, 'seller_type') === 'dealer'
    || /\b(?:gewerblicher Verkauf|Händlerverkauf|Verkäufer\s*:\s*Händler|seller\s*:\s*dealer)\b/iu.test(r.listing);
}
function initDraft(r) {
  clearDraft();
  const blocked = dealer(r);
  el('draft-form').hidden = blocked;
  el('draft-intro').textContent = blocked ? 'This listing identifies a dealer. The ÖAMTC private-to-private form does not apply.' : 'For a private-to-private sale only. Review the vehicle facts; add only defects you can document. The asking price is never copied into the agreed price.';
  el('d-make').value = sourced(r, 'make');
  el('d-model').value = [sourced(r, 'model'), sourced(r, 'version')].filter(Boolean).join(' ').slice(0, 75);
  el('d-reg').value = sourced(r, 'first_registration') || r.year || '';
  el('d-km').value = r.km ?? '';
  el('d-vin').value = r.vin?.value || sourced(r, 'vin');
}
function addDefect(what = '', proof = '', check = null) {
  if (el('defects').children.length >= 8) return null;
  const row = item('fieldset', '');
  row.className = 'defect-row';
  row.append(item('legend', 'One documented defect'));
  for (const [text, css, max] of [['Confirmed defect', 'defect', 120], ['Evidence (report, invoice or inspection reference)', 'evidence', 110]]) {
    const label = item('label', text), input = document.createElement('input');
    input.className = css;
    input.maxLength = max;
    input.required = true;
    label.append(input);
    row.append(label);
  }
  row.querySelector('.defect').value = what;
  row.querySelector('.evidence').value = proof;
  if (check !== null) row.dataset.check = String(check);
  row.append(btn('Remove defect', () => {
    row.remove();
    updateNote();
  }));
  el('defects').append(row);
  if (check === null) row.querySelector('input').focus();
  updateNote();
  return row;
}
function draftData() {
  const r = active, fields = Object.fromEntries(draftInputs.map(k => [k, el(`d-${k}`).value.trim()]));
  const defects = Array.from(el('defects').children, row => ({what: row.querySelector('.defect').value.trim(), proof: row.querySelector('.evidence').value.trim()}));
  const extras = {};
  // The posting's own words, so the German draft shows what the seller wrote.
  for (const [key, de] of [['engine', 'Motor'], ['version', 'Ausführung'], ['power_kw', 'Leistung laut Inserat'], ['fuel', 'Kraftstoff'], ['gearbox', 'Getriebe'], ['build_year', 'Baujahr laut Inserat']]) {
    const value = fact(r, key)?.quote;
    if (value) extras[de] = value;
  }
  return {fields, defects, extras, sample: r.sample};
}
function euroAgreement(value) {
  return value ? `${value.replace('.',',')} EUR` : '';
}
function draftLines(d) {
  const f = d.fields;
  return [d.sample ? 'MUSTER · KEIN ECHTES INSERAT' : 'PRIVATKAUF · UNTERLAGEN ZUR PRÜFUNG',
    `Fahrzeug: ${f.make||'[Marke offen]'} ${f.model||'[Typ offen]'}`,
    `Erstzulassung: ${f.reg||'offen'} · Kilometerstand: ${f.km?f.km+' km':'offen'}`,
    `FIN: ${f.vin||'offen'}`,
    ...Object.entries(d.extras).map(([k, v]) => `${k}: ${v}`),
    `Vereinbarter Kaufpreis: ${euroAgreement(f.price)||'offen / nicht vereinbart'}`,
    `Käufer: ${f.buyer||'offen'} · Anschrift: ${f['buyer-address']||'offen'}`,
    `Verkäufer: ${f.seller||'offen'} · Anschrift: ${f['seller-address']||'offen'}`,
    '',
    'Dokumentierte Mängel und Belege:',
    ...(d.defects.length ? d.defects.map((v, i) => `${i+1}. ${v.what||'[Mangel offen]'} — ${v.proof||'[Beleg offen]'}`) : ['Keine Einträge. Keine Zusicherung der Mängelfreiheit.']),
    '',
    'Entwurf. Offene Angaben und Vertragsbedingungen gemeinsam prüfen und ergänzen. Nicht unterschrieben.'];
}
function draftChanged() {
  draftRevision++;
  dropPdf();
  el('draft-status').textContent = '';
  el('d-checked').checked = false;
  el('add-defect').disabled = el('defects').children.length >= 8;
  if (!active) return;
  el('draft-preview').textContent = draftLines(draftData()).join('\n');
  const open = active.checks.flatMap((c, i) => {
    const row = el('defects').querySelector(`[data-check="${i}"]`), documented = row?.querySelector('.defect').value.trim() && row.querySelector('.evidence').value.trim();
    return ['Not sure', 'Concern'].includes(answers[i]) && !documented ? [c.title] : [];
  });
  el('open-observations').textContent = open.length ? `Viewing note only, not included as defects: ${open.join('; ')}.` : 'Unconfirmed observations stay in the viewing note, not in the contract.';
}
function pdfLibrary() {
  if (!libraryPromise) libraryPromise = new Promise((resolve, reject) => {
    const s = document.createElement('script');
    s.src = '/vendor/pdf-lib.js';
    s.onload = resolve;
    s.onerror = () => {
      libraryPromise = null;
      reject(Error('The local PDF library could not be loaded.'));
    };
    document.head.append(s);
  });
  return libraryPromise;
}
async function fillPrivateForm(bytes, d) {
  const digest = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)), b => b.toString(16).padStart(2, '0')).join('');
  if (digest !== blankSha256) throw Error('This is not the supported blank September 2026 ÖAMTC form. No fields were changed.');
  if (!globalThis.PDFLib) await pdfLibrary();
  const {PDFDocument} = globalThis.PDFLib;
  // This exact, small, hash-checked form does not need timer-based parsing/saving slices
  // (background/embedded browser tabs can suspend those timers indefinitely).
  return writeDraft(await PDFDocument.load(bytes, {parseSpeed: Infinity}), d);
}
async function writeDraft(pdf, d) {
  const {StandardFonts, rgb} = globalThis.PDFLib, form = pdf.getForm(), font = await pdf.embedFont(StandardFonts.Helvetica), f = d.fields;
  if (d.defects.some(v => !v.what || !v.proof)) throw Error('Each documented defect needs both a description and an evidence reference.');
  const stamp = d.sample ? 'MUSTER - ENTWURF - NICHT UNTERSCHRIEBEN' : 'ENTWURF - NICHT UNTERSCHRIEBEN';
  const fill = (key, value) => {
    if (!value) return;
    const field = form.getTextField(key);
    field.setText(value);
    field.setFontSize(0);
    field.defaultUpdateAppearances(font);
  };
  // Only these named text fields. Do not select warranty/payment checkboxes or write signatures/dates by implication.
  for (const [key, value] of Object.entries({Marke: f.make, Type: f.model, FIN: f.vin, Erstzulassung: f.reg, Kilometerstand: f.km, Preis: euroAgreement(f.price), 'Käufer': f.buyer, 'Anschrift Käufer': f['buyer-address'], 'Verkäufer': f.seller, 'Anschrift Verkäufer': f['seller-address'], Anmerkungen: 'Siehe beigefügtes Entwurfsblatt: Fahrzeugangaben und dokumentierte Mängel.'})) fill(key, value);
  d.defects.slice(0, 4).forEach((v, i) => fill(`Anmerkungen ${i+2}`, `${i+1}. ${v.what} (${v.proof})`));
  for (const page of pdf.getPages()) page.drawText(stamp, {x: 26, y: page.getHeight() - 12, size: 8, font, color: rgb(.45, .16, .12)});
  // The annex retains full evidence, including defects that do not fit the standard notes fields.
  let page, y;
  function newPage() {
    page = pdf.addPage([595, 842]);
    y = 790;
    page.drawText(stamp, {x: 38, y, font, size: 13});
    y -= 34;
  }
  newPage();
  for (const line of draftLines(d)) {
    let row = '';
    const flush = () => {
      if (y < 52) newPage();
      page.drawText(row, {x: 38, y, font, size: 10});
      y -= 16;
      row = '';
    };
    for (const ch of line) {
      if (font.widthOfTextAtSize(row + ch, 10) > 515) flush();
      row += ch;
    }
    flush();
  }
  pdf.setTitle(stamp);
  return pdf.save({updateFieldAppearances: false, objectsPerTick: Infinity});
}
if (typeof document === 'undefined' && typeof module === 'object') {
  module.exports = {draftLines, writeDraft, fillPrivateForm, dealer};
} else {
  el('add-defect').onclick = () => addDefect();
  el('draft-form').addEventListener('input', e => {
    if (e.target.closest('#defects')) updateNote();
    else if (e.target.id !== 'd-checked') draftChanged();
    else {
      draftRevision++;
      dropPdf();
      el('draft-status').textContent = '';
    }
  });
  el('draft-form').onsubmit = async e => {
    e.preventDefault();
    if (!active || dealer(active) || draftBusy || !el('d-checked').checked) return;
    const rev = draftRevision, data = draftData();
    dropPdf();
    try {
      draftBusy = true;
      el('fill-pdf').disabled = true;
      el('draft-status').textContent = 'Getting the ÖAMTC blank and filling your draft in this tab…';
      const response = await fetch('/api/buyer/contract-blank', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: '{}', signal: controller.signal});
      if (!response.ok) {
        const e = await response.json().catch(() => ({}));
        throw Error(e.error || 'The ÖAMTC blank is unavailable. Your entries are still here.');
      }
      if (rev !== draftRevision) return;
      const result = await fillPrivateForm(await response.arrayBuffer(), data);
      if (rev !== draftRevision) return;
      draftUrl = URL.createObjectURL(new Blob([result], {type: 'application/pdf'}));
      el('draft-download').href = draftUrl;
      el('draft-download').hidden = false;
      el('draft-status').textContent = 'Unsigned draft ready. Read every page and complete open items with the seller.';
    } catch (err) {
      if (rev === draftRevision) el('draft-status').textContent = err.message.includes('encode') ? 'This form font cannot represent one of the characters. Nothing was exported. Use the original fillable form for those entries.' : err.message;
    } finally {
      draftBusy = false;
      el('fill-pdf').disabled = false;
    }
  };
}