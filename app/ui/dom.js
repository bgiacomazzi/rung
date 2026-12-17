// Building the page.
//
// Text from a file is only ever put on screen as text: `h` and `text` make
// text nodes. The one place markup is parsed is `drawing`, and it takes
// nothing but an SVG that rung-render made on the Rust side, where every
// character from the file was escaped. It is parsed apart from the page,
// checked element by element and attribute by attribute, and only then
// put on the page.

export const $ = (id) => document.getElementById(id);

// h('div', { class: 'x', on: { click }, data: { tag } }, 'text', child, [more])
export function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (value == null || value === false) continue;
    if (key === 'class') el.className = value;
    else if (key === 'on') for (const [name, fn] of Object.entries(value)) el.addEventListener(name, fn);
    else if (key === 'data') for (const [name, v] of Object.entries(value)) { if (v != null) el.dataset[name] = String(v); }
    else el.setAttribute(key, value === true ? '' : String(value));
  }
  add(el, children);
  return el;
}

export function add(el, ...children) {
  for (const child of children.flat(Infinity)) {
    if (child == null || child === false) continue;
    el.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return el;
}

export function clear(el) {
  el.replaceChildren();
  return el;
}

// What makes something that is not a button answer like one: a click, and
// Enter when it has the keyboard's focus. Spread into the props of `h`.
export function pressed(run) {
  return { tabindex: 0, on: { click: run, keydown: (event) => { if (event.key === 'Enter') run(event); } } };
}

const FLASH_MS = 1700;   // a little longer than the animation in app.css

// Shows what was jumped to: it is tinted for a moment.
export function flash(el) {
  el.classList.add('flash');
  setTimeout(() => el.classList.remove('flash'), FLASH_MS);
}

// What rung-render writes: these elements, with these attributes and the
// `data-` ones the page reads. Anything else in a drawing means something
// is wrong, and the drawing is not shown. The list has no attribute that
// runs script (`on...`), points anywhere (`href`, `xlink:href`) or
// carries style (`style`), and none of the listed ones may hold a `url`
// reference.
const SVG_ELEMENTS = new Set(['svg', 'g', 'path', 'rect', 'circle', 'text', 'title']);
const SVG_ATTRIBUTES = new Set(['class', 'd', 'x', 'y', 'width', 'height', 'cx', 'cy', 'r', 'transform', 'text-anchor',
  'viewBox', 'role', 'aria-label', 'xml:space']);

// `namespace` is the one the drawing's elements are in.
function attributeIsKnown(attribute, namespace) {
  const { name, value } = attribute;
  if (name === 'xmlns') return value === namespace;
  if (name.startsWith('data-')) return true;
  return SVG_ATTRIBUTES.has(name) && !/url\s*\(/i.test(value);
}

// The root of `svg` as an element of this page, or null when it holds
// anything rung-render does not write. Nothing of it touches the page
// before every node has been looked at.
function checkedDrawing(svg) {
  const parsed = new DOMParser().parseFromString(svg, 'image/svg+xml');
  const root = parsed.documentElement;
  // Only an element in the SVG namespace is one of the browser's SVG elements.
  if (!(root instanceof SVGSVGElement)) return null;
  const nodes = parsed.createNodeIterator(root);
  for (let node = nodes.nextNode(); node; node = nodes.nextNode()) {
    if (node.nodeType === Node.TEXT_NODE) continue;
    if (node.nodeType !== Node.ELEMENT_NODE) return null;
    if (!(node instanceof SVGElement) || !SVG_ELEMENTS.has(node.localName)) return null;
    for (const attribute of node.attributes) if (!attributeIsKnown(attribute, root.namespaceURI)) return null;
  }
  return document.adoptNode(root);
}

// Places one drawing made by rung-render.
export function drawing(svg) {
  const box = h('div', { class: 'bd' });
  const root = checkedDrawing(svg);
  if (!root) {
    box.append('This drawing could not be shown.');
    box.classList.add('bad');
    return box;
  }
  box.append(root);
  // The hover card says what an instruction is; a second, native tooltip
  // from the same text would sit on top of it.
  for (const title of box.querySelectorAll('g.rg-el > title')) title.remove();
  return box;
}

const KEYWORDS = new Set(('IF THEN ELSE ELSIF END_IF CASE OF END_CASE FOR TO BY DO END_FOR WHILE END_WHILE ' +
  'REPEAT UNTIL END_REPEAT RETURN EXIT TRUE FALSE AND OR XOR NOT MOD VAR END_VAR VAR_INPUT VAR_OUTPUT ' +
  'VAR_IN_OUT VAR_TEMP VAR_GLOBAL CONSTANT PROGRAM END_PROGRAM FUNCTION END_FUNCTION FUNCTION_BLOCK ' +
  'END_FUNCTION_BLOCK').split(' '));

// One line of structured text with keywords and a trailing comment tinted.
// Only for reading comfort: the text is never changed.
export function codeLine(line) {
  const out = [];
  const comment = line.indexOf('//');
  const code = comment < 0 ? line : line.slice(0, comment);
  let last = 0;
  for (const match of code.matchAll(/[A-Za-z_][A-Za-z0-9_]*/g)) {
    if (!KEYWORDS.has(match[0].toUpperCase())) continue;
    out.push(code.slice(last, match.index), h('span', { class: 'kw' }, match[0]));
    last = match.index + match[0].length;
  }
  out.push(code.slice(last));
  if (comment >= 0) out.push(h('span', { class: 'co' }, line.slice(comment)));
  return out;
}

// A numbered line of text.
export function numbered(number, line) {
  return h('div', { class: 'ln' }, h('span', { class: 'no' }, number), codeLine(line));
}

export function plural(count, one, many) {
  return count === 1 ? `1 ${one}` : `${count} ${many}`;
}
