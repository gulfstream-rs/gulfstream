import { config } from './config.js';

const SESSION_KEY = 'gulfstream:session';
const RETRY_DELAY_MS = 800;

export class ApiError extends Error {
  constructor(message, { status = 0, code = 'network', requestId = null } = {}) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.requestId = requestId;
  }
}

/** Session of this tab: `{ account, csrf_token }`. The CSRF token is stable for the whole session. */
export function cachedSession() {
  try {
    return JSON.parse(sessionStorage.getItem(SESSION_KEY));
  } catch {
    return null;
  }
}

function storeSession(session) {
  try {
    if (session) sessionStorage.setItem(SESSION_KEY, JSON.stringify(session));
    else sessionStorage.removeItem(SESSION_KEY);
  } catch { /* Without storage the session is fetched again on every page. */ }
  current = session ? Promise.resolve(session) : null;
}

let current = null;

/** Fetches the session once per page. Resolves to `null` when signed out. */
export function session() {
  current ??= request(config.api.session, { allowSignedOut: true }).then((value) => {
    storeSession(value);
    return value;
  }, (error) => {
    current = null;
    if (error.status !== 401) throw error;
    storeSession(null);
    return null;
  });
  return current;
}

export function goToLogin() {
  storeSession(null);
  const next = window.location.pathname + window.location.search;
  const login = config.routes.login;
  window.location.replace(next === config.routes.dashboard ? login : `${login}?next=${encodeURIComponent(next)}`);
  // Keeps callers waiting while the browser leaves the page.
  return new Promise(() => {});
}

async function toError(response) {
  const body = await response.json().catch(() => null);
  return new ApiError(body?.error?.message ?? `The server answered with ${response.status}.`, {
    status: response.status,
    code: body?.error?.code ?? 'unknown',
    requestId: response.headers.get('x-request-id'),
  });
}

/**
 * Calls the API. `json` sends a body; `allowSignedOut` reports a missing
 * session as an error instead of opening the sign-in page.
 */
export async function request(url, { method = 'GET', json, headers = {}, allowSignedOut = false, signal } = {}) {
  const reads = method === 'GET';
  const init = { method, headers: new Headers(headers), credentials: 'same-origin', signal };
  if (json !== undefined) {
    init.headers.set('content-type', 'application/json');
    init.body = JSON.stringify(json);
  }
  if (!reads) {
    const token = cachedSession()?.csrf_token ?? (allowSignedOut ? null : (await session())?.csrf_token);
    if (token) init.headers.set(config.csrf_header_name, token);
  }
  for (let attempt = 0; ; attempt += 1) {
    let error;
    try {
      const response = await fetch(url, init);
      if (response.ok) return response.status === 204 ? null : await response.json().catch(() => null);
      error = await toError(response);
    } catch (cause) {
      if (cause.name === 'AbortError') throw cause;
      error = new ApiError('The server could not be reached. Check your connection.');
    }
    if (error.status === 401 && !allowSignedOut) return goToLogin();
    // Reads are safe to repeat once after a hiccup.
    if (!reads || attempt > 0 || ![0, 503].includes(error.status)) throw error;
    await new Promise((resolve) => { window.setTimeout(resolve, RETRY_DELAY_MS); });
  }
}

export async function login(email, password) {
  storeSession(await request(config.api.login, { method: 'POST', json: { email, password }, allowSignedOut: true }));
}

export async function logout() {
  await request(config.api.logout, { method: 'POST' });
  storeSession(null);
  window.location.assign(config.routes.login);
}

/** Uploads a form with progress. `fetch` cannot report upload progress. */
export async function upload(url, body, { headers = {}, onProgress, signal }) {
  const token = (await session())?.csrf_token;
  return new Promise((resolve, reject) => {
    const transfer = new XMLHttpRequest();
    transfer.open('POST', url);
    if (token) transfer.setRequestHeader(config.csrf_header_name, token);
    for (const [name, value] of Object.entries(headers)) transfer.setRequestHeader(name, value);
    transfer.upload.addEventListener('progress', (event) => { if (event.lengthComputable) onProgress(event.loaded, event.total); });
    transfer.addEventListener('load', () => {
      let result = null;
      try { result = JSON.parse(transfer.responseText); } catch { /* Reported by status below. */ }
      if (transfer.status >= 200 && transfer.status < 300) resolve(result);
      else reject(new ApiError(result?.error?.message ?? `The server answered with ${transfer.status}.`, { status: transfer.status, code: result?.error?.code }));
    });
    transfer.addEventListener('error', () => reject(new ApiError('The connection was interrupted.')));
    transfer.addEventListener('abort', () => reject(new DOMException('Upload cancelled', 'AbortError')));
    signal?.addEventListener('abort', () => transfer.abort());
    transfer.send(body);
  });
}
