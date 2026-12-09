/** Name of the native messaging host, as registered by scripts/install.sh. */
export const HOST = 'com.tuzkituan.nidm';

export interface Reply {
  ok: boolean;
  error?: string;
}

export const enabled = storage.defineItem<boolean>('local:enabled', { fallback: true });
export const lastError = storage.defineItem<string>('local:lastError', { fallback: '' });

/** Hands a link to nidm with the cookies and referrer the browser would send. */
export async function sendToNidm(url: string, referrer?: string): Promise<Reply> {
  const cookies = (await browser.cookies.getAll({ url })).map((c) => `${c.name}=${c.value}`).join('; ');
  let reply: Reply;
  try {
    reply = (await browser.runtime.sendNativeMessage(HOST, {
      url,
      referrer: referrer || undefined,
      cookies: cookies || undefined,
      userAgent: navigator.userAgent,
    })) as Reply;
  } catch (e) {
    reply = { ok: false, error: e instanceof Error ? e.message : String(e) };
  }
  await lastError.setValue(reply.ok ? '' : (reply.error ?? 'unknown error'));
  return reply;
}
