// Hover cards. On a tag: its type, description, where it is written and how
// often it is used. On an instruction's symbol: what it does, in plain words.

import { $, h, add, clear, plural } from './dom.js';
import { call } from './api.js';
import { roleLine } from './roles.js';

const DELAY_MS = 120;
// Where the card stands from the pointer, and the least it keeps from the window's edge.
const BESIDE = 14;
const BELOW = 18;
const ABOVE = 10;
const EDGE = 4;

// What a pointer position is over: a tag, a routine name, an instruction's
// symbol, or nothing.
export function subjectAt(target) {
  if (!(target instanceof Element) || !target.closest('.bd')) return null;
  const scope = target.closest('[data-doc]');
  const where = scope ? {
    doc: Number(scope.dataset.doc),
    routine: scope.dataset.routine == null ? null : Number(scope.dataset.routine),
  } : null;
  const label = target.closest('[data-tag], [data-name]');
  if (label && where) {
    const kind = label.dataset.tag != null ? 'tag' : 'name';
    return { kind, text: kind === 'tag' ? label.dataset.tag : label.dataset.name, ...where, el: label };
  }
  const symbol = target.closest('.rg-sym');
  const instruction = symbol && symbol.closest('[data-mnemonic]');
  if (instruction && instruction.dataset.help) {
    return { kind: 'help', text: instruction.dataset.mnemonic, help: instruction.dataset.help, el: symbol };
  }
  return null;
}

const cards = new Map();

// The card of a tag or routine name, asked for once.
export function cardFor(subject) {
  const key = [subject.doc, subject.routine, subject.kind, subject.text].join('\u0000');
  if (!cards.has(key)) {
    const args = { doc: subject.doc, routine: subject.routine, kind: subject.kind, text: subject.text };
    cards.set(key, call('hover', args).catch(() => null));
  }
  return cards.get(key);
}

// A new file: the old cards are about something else.
export function forgetCards() {
  cards.clear();
}

export function cardContent(subject, card) {
  if (subject.kind === 'help') {
    return [h('div', null, h('b', null, subject.text)), h('div', null, subject.help)];
  }
  if (!card) return null;
  if (card.routine) {
    return [h('div', null, h('b', null, card.name)), h('div', { class: 'dim' }, 'Routine')];
  }
  const written = card.writerCount === 0
    ? 'Not written anywhere in this file'
    : `${card.writersLabel} ${card.writers.join(', ')}` +
      (card.writerCount > card.writers.length ? ` and ${card.writerCount - card.writers.length} more` : '');
  return [
    h('div', null, h('b', null, card.name), card.dataType ? h('span', { class: 'dim' }, ' ' + card.dataType) : null),
    card.role ? roleLine(card.role) : null,
    card.description ? h('div', null, card.description) : null,
    card.aliasFor ? h('div', null, 'Alias for ', h('span', { class: 'mono' }, card.aliasFor)) : null,
    h('div', { class: 'dim' }, card.scope),
    h('div', { class: 'dim' }, `${written} · ${plural(card.uses, 'use', 'uses')}`),
  ];
}

export function initHover() {
  const pop = $('pop');
  let current = null;   // the element the card is for
  let timer = null;
  let at = { x: 0, y: 0 };

  function hide() {
    clearTimeout(timer);
    current = null;
    pop.classList.remove('on');
  }

  function place() {
    const box = pop.getBoundingClientRect();
    const left = Math.max(EDGE, Math.min(at.x + BESIDE, window.innerWidth - box.width - 2 * EDGE));
    const below = at.y + BELOW;
    const top = below + box.height > window.innerHeight - EDGE ? Math.max(EDGE, at.y - box.height - ABOVE) : below;
    pop.style.left = left + 'px';
    pop.style.top = top + 'px';
  }

  function show(subject, card) {
    const content = cardContent(subject, card);
    if (!content || current !== subject.el) return;
    add(clear(pop), content);
    pop.classList.add('on');
    place();
  }

  document.addEventListener('mousemove', (event) => {
    at = { x: event.clientX, y: event.clientY };
    const subject = subjectAt(event.target);
    if (!subject) return hide();
    if (subject.el === current) {
      if (pop.classList.contains('on')) place();
      return;
    }
    hide();
    current = subject.el;
    timer = setTimeout(() => {
      if (subject.kind === 'help') show(subject, null);
      else cardFor(subject).then((card) => show(subject, card));
    }, DELAY_MS);
  });
  document.addEventListener('scroll', hide, true);
  document.addEventListener('mouseleave', hide);
  document.addEventListener('keydown', hide);
}
