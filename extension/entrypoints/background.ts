import { enabled, sendToNidm } from '@/lib/nidm';

const MENU_ID = 'nidm-download-link';

/** Links handed back to the browser because nidm could not take them. */
const fallback = new Set<string>();

export default defineBackground(() => {
  browser.runtime.onInstalled.addListener(() => {
    browser.contextMenus.create({ id: MENU_ID, title: 'Download with nidm', contexts: ['link'] });
  });

  browser.contextMenus.onClicked.addListener((info) => {
    if (info.menuItemId === MENU_ID && info.linkUrl) void sendToNidm(info.linkUrl, info.pageUrl);
  });

  browser.downloads.onCreated.addListener(async (item) => {
    const url = item.finalUrl || item.url;
    // blob:, data: and file: downloads only exist inside the browser.
    if (!/^https?:/i.test(url) || !(await enabled.getValue())) return;
    if (fallback.delete(url)) return;

    await browser.downloads.cancel(item.id).catch(() => {});
    await browser.downloads.erase({ id: item.id }).catch(() => {});
    const reply = await sendToNidm(url, item.referrer);
    if (!reply.ok) {
      fallback.add(url);
      await browser.downloads.download({ url });
    }
  });
});
