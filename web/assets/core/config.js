export const { page, config } = window.GULFSTREAM;

/** Fills `{name}` placeholders of an endpoint template. */
export function endpoint(template, ...values) {
  let index = 0;
  return template.replace(/\{[a-z_]+\}/g, () => encodeURIComponent(values[index++]));
}

/** Appends query parameters, leaving out empty ones. */
export function withQuery(url, parameters) {
  const search = new URLSearchParams();
  for (const [name, value] of Object.entries(parameters)) {
    if (value !== null && value !== undefined && value !== '') search.set(name, value);
  }
  return search.size ? `${url}?${search}` : url;
}

export const mediaPage = (id) => `${config.routes.media}/${encodeURIComponent(id)}`;
export const watchPage = (id) => `${config.routes.watch}/${encodeURIComponent(id)}`;
export const posterUrl = (id) => endpoint(config.api.media_poster_template, id);
