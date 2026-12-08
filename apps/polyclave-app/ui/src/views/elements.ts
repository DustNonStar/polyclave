// DOM construction helpers. All text goes through textContent, so renderer input is never parsed as HTML.
type Attrs = Record<string, string | number | boolean | null | undefined | EventListener>;
type Child = Node | string | null | undefined | false;

export function byId<T extends HTMLElement = HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw Error('Missing ' + id);
  return node as T;
}

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, attrs?: Attrs | null, ...children: Child[]): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [key, value] of Object.entries(attrs)) {
      if (value === undefined || value === null || value === false) continue;
      if (key.startsWith('on') && typeof value === 'function') node.addEventListener(key.slice(2), value);
      else if (key === 'class') node.className = String(value);
      else if (key === 'text') node.textContent = String(value);
      else if (key.startsWith('data-') || key.startsWith('aria-') || key === 'role' || key === 'title' || key === 'for' || key === 'tabindex') node.setAttribute(key, value === true ? 'true' : String(value));
      else (node as unknown as Record<string, unknown>)[key] = value;
    }
  }
  append(node, children);
  return node;
}

export function append(node: Node, children: Child[]): void {
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    node.appendChild(typeof child === 'string' ? document.createTextNode(child) : child);
  }
}

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, text?: string, cls?: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (cls) node.className = cls;
  return node;
}

export function button(text: string | Child[], action: () => void, cls?: string, attrs?: Attrs): HTMLButtonElement {
  const b = h('button', { type: 'button', class: cls, ...attrs });
  if (typeof text === 'string') b.textContent = text;
  else append(b, text);
  b.addEventListener('click', action);
  return b;
}

/** A deliberately small Markdown subset. All input remains text, never HTML. */
function inline(parent: Node, text: string, depth = 0): void {
  if (depth >= 4) { parent.appendChild(document.createTextNode(text)); return; }
  // Record the next delimiter in one backwards pass, keeping malformed input linear.
  const next: Record<string, Int32Array> = {};
  for (const marker of ['`', '*', '**', '_', '__', '](', ')']) {
    const positions = new Int32Array(text.length + 1);
    let found = -1;
    for (let i = text.length - 1; i >= 0; i--) {
      if (text.startsWith(marker, i)) found = i;
      positions[i] = found;
    }
    positions[text.length] = -1;
    next[marker] = positions;
  }
  const lookup = (marker: string, from: number): number => next[marker]?.[from] ?? -1;
  let start = 0;
  let i = 0;
  const flush = (end: number): void => {
    if (end > start) parent.appendChild(document.createTextNode(text.slice(start, end)));
  };
  while (i < text.length) {
    const ch = text[i];
    let marker = '';
    if (ch === '`') marker = '`';
    else if (ch === '*' || ch === '_') marker = text[i + 1] === ch ? ch + ch : ch;
    if (marker) {
      const end = lookup(marker, i + marker.length);
      if (end > i + marker.length) {
        flush(i);
        const node = document.createElement(marker === '`' ? 'code' : marker.length === 2 ? 'strong' : 'em');
        if (marker === '`') { node.className = 'inline'; node.textContent = text.slice(i + 1, end); }
        else inline(node, text.slice(i + marker.length, end), depth + 1);
        parent.appendChild(node);
        i = end + marker.length; start = i; continue;
      }
    } else if (ch === '[' && (i === 0 || text[i - 1] !== '!')) {
      const mid = lookup('](', i + 1);
      const end = mid < 0 ? -1 : lookup(')', mid + 2);
      if (mid > i + 1 && end > mid + 2) {
        const url = text.slice(mid + 2, end);
        if (/^https?:\/\//i.test(url)) {
          try {
            const parsed = new URL(url);
            if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
              flush(i);
              const link = document.createElement('a');
              link.href = url; link.rel = 'noopener noreferrer'; link.target = '_blank';
              link.textContent = text.slice(i + 1, mid);
              parent.appendChild(link);
              i = end + 1; start = i; continue;
            }
          } catch { /* Invalid destinations remain literal text. */ }
        }
        i = end + 1; continue;
      }
    }
    i++;
  }
  flush(text.length);
}

export function richText(text: string): DocumentFragment {
  const out = document.createDocumentFragment();
  const lines = text.split('\n');
  const cells = (line: string): string[] => line.replace(/^\s*\||\|\s*$/g, '').split('|').map(cell => cell.trim());
  const separator = (line: string): boolean => {
    const parts = cells(line);
    return line.includes('|') && parts.length > 0 && parts.every(cell => /^:?-{3,}:?$/.test(cell));
  };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? '';
    if (line.startsWith('```')) {
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !(lines[i] ?? '').startsWith('```')) codeLines.push(lines[i++] ?? '');
      if (i < lines.length) i++;
      const pre = document.createElement('pre');
      const code = document.createElement('code');
      code.textContent = codeLines.join('\n');
      pre.appendChild(code); out.appendChild(pre); continue;
    }
    if (i + 1 < lines.length && line.includes('|') && separator(lines[i + 1] ?? '')) {
      const wrap = document.createElement('div'); wrap.className = 'markdown-table';
      const table = document.createElement('table');
      const head = document.createElement('thead');
      const body = document.createElement('tbody');
      const row = (value: string, tag: 'th' | 'td'): HTMLTableRowElement => {
        const tr = document.createElement('tr');
        for (const cell of cells(value)) { const td = document.createElement(tag); inline(td, cell); tr.appendChild(td); }
        return tr;
      };
      head.appendChild(row(line, 'th')); i += 2;
      while (i < lines.length && (lines[i] ?? '').includes('|') && (lines[i] ?? '').trim()) body.appendChild(row(lines[i++] ?? '', 'td'));
      table.append(head, body); wrap.appendChild(table); out.appendChild(wrap); continue;
    }
    const heading = /^(#{1,6})\s+(.+)$/.exec(line);
    if (heading) {
      const node = document.createElement(('h' + (heading[1]?.length ?? 1)) as 'h1');
      inline(node, heading[2] ?? ''); out.appendChild(node); i++; continue;
    }
    const list = /^\s*(?:([-+*])|([0-9]+)\.)\s+(.+)$/.exec(line);
    if (list) {
      const ordered = Boolean(list[2]); const node = document.createElement(ordered ? 'ol' : 'ul');
      while (i < lines.length) {
        const item = /^\s*(?:([-+*])|([0-9]+)\.)\s+(.+)$/.exec(lines[i] ?? '');
        if (!item || Boolean(item[2]) !== ordered) break;
        const li = document.createElement('li'); inline(li, item[3] ?? ''); node.appendChild(li); i++;
      }
      out.appendChild(node); continue;
    }
    if (/^\s*>/.test(line)) {
      const quote = document.createElement('blockquote');
      while (i < lines.length && /^\s*>/.test(lines[i] ?? '')) {
        if (quote.childNodes.length) quote.appendChild(document.createTextNode('\n'));
        inline(quote, (lines[i++] ?? '').replace(/^\s*> ?/, ''));
      }
      out.appendChild(quote); continue;
    }
    inline(out, line);
    i++;
    if (i < lines.length) out.appendChild(document.createTextNode('\n'));
  }
  return out;
}

export function svgEl<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number> = {}): SVGElementTagNameMap[K] {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, String(v));
  return node;
}

export const short = (sha: string | null | undefined, n = 7): string => (sha ? sha.slice(0, n) : '—');
export const basename = (path: string): string => path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path;
export function compact(n: number): string {
  if (n >= 1e6) return (n / 1e6).toFixed(n >= 1e7 ? 0 : 1) + 'M';
  if (n >= 1e3) return (n / 1e3).toFixed(n >= 1e4 ? 0 : 1) + 'K';
  return String(n);
}

export function growPrompt(): void {
  const p = byId<HTMLTextAreaElement>('prompt');
  p.style.height = 'auto';
  p.style.height = Math.min(200, p.scrollHeight) + 'px';
}
