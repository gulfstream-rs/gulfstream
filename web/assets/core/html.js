/**
 * Auto-escaping HTML templates.
 *
 * Every interpolated value is escaped unless it is itself the result of
 * `html`. Arrays are joined; `null`, `undefined` and `false` render nothing.
 */
class SafeHtml {
  constructor(value) {
    this.value = value;
  }

  toString() {
    return this.value;
  }
}

const ENTITIES = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

function serialize(value) {
  if (value === null || value === undefined || value === false) return '';
  if (value instanceof SafeHtml) return value.value;
  if (Array.isArray(value)) return value.map(serialize).join('');
  return String(value).replace(/[&<>"']/g, (character) => ENTITIES[character]);
}

export function html(strings, ...values) {
  return new SafeHtml(strings.reduce((output, part, index) => output + serialize(values[index - 1]) + part));
}
