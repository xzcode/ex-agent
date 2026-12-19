import { escapeHtml } from './domain.js';

/** A deliberately small, safe Markdown renderer: no raw HTML, images or executable URLs. */
function inline(text) {
  const tokens = [];
  const protect = html => { const id = tokens.length; tokens.push(html); return '\uE000' + id + '\uE001'; };
  let source = String(text).replace(/[\uE000\uE001]/g, '');
  source = source.replace(/`([^`]+)`/g, (_, code) => protect('<code>' + escapeHtml(code) + '</code>'));
  source = source.replace(/\[([^\]\n]+)\]\(([^\s)]+)\)/g, (whole, label, target) => {
    let url;
    try { url = new URL(target); } catch { return whole; }
    if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password) return whole;
    return protect('<a href="' + escapeHtml(url.href) + '" target="_blank" rel="noopener noreferrer">' + escapeHtml(label) + '</a>');
  });
  source = escapeHtml(source).replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
  return source.replace(/\uE000(\d+)\uE001/g, (_, id) => tokens[Number(id)] ?? '');
}
export function markdown(text, copyLabel = 'Copy code') {
  const lines = String(text ?? '').replace(/\r\n?/g, '\n').split('\n');
  const result = [];
  let paragraph = [];
  let list = null;
  let code = null;
  let language = '';
  const flushParagraph = () => { if (paragraph.length) { result.push('<p>' + paragraph.map(inline).join('<br>') + '</p>'); paragraph = []; } };
  const closeList = () => { if (list) { result.push('</' + list + '>'); list = null; } };
  const flushCode = () => {
    const safeLanguage = /^[A-Za-z0-9_+#.-]{0,30}$/.test(language) ? language : '';
    result.push('<div class="code-block"><div class="code-header"><span>' + escapeHtml(safeLanguage || 'code') + '</span><button class="text-button" type="button" data-action="copy-code">' + escapeHtml(copyLabel) + '</button></div><pre tabindex="0"><code>' + escapeHtml(code.join('\n')) + '</code></pre></div>');
    code = null;
  };
  for (const line of lines) {
    const fence = /^\s*```(.*)$/.exec(line);
    if (fence) {
      if (code) flushCode();
      else { flushParagraph(); closeList(); code = []; language = fence[1].trim(); }
      continue;
    }
    if (code) { code.push(line); continue; }
    if (!line.trim()) { flushParagraph(); closeList(); continue; }
    const heading = /^(#{1,4})\s+(.+)$/.exec(line);
    const bullet = /^\s*[-*+]\s+(.+)$/.exec(line);
    const number = /^\s*\d+\.\s+(.+)$/.exec(line);
    if (heading) { flushParagraph(); closeList(); const n = heading[1].length + 2; result.push('<h' + n + '>' + inline(heading[2]) + '</h' + n + '>'); }
    else if (bullet || number) {
      flushParagraph(); const kind = bullet ? 'ul' : 'ol';
      if (list !== kind) { closeList(); result.push('<' + kind + '>'); list = kind; }
      result.push('<li>' + inline((bullet || number)[1]) + '</li>');
    } else { closeList(); paragraph.push(line); }
  }
  if (code) flushCode();
  flushParagraph(); closeList();
  return result.join('');
}
