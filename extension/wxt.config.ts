import { defineConfig } from 'wxt';

export default defineConfig({
  manifest: ({ browser }) => ({
    name: 'NIDM',
    description: 'Send downloads and links to the NIDM download manager',
    permissions: ['downloads', 'cookies', 'contextMenus', 'nativeMessaging', 'storage'],
    // Cookies for any site, so downloads behind a login keep working in NIDM.
    host_permissions: ['<all_urls>'],
    // Public key only: pins the Chrome extension ID to fhaabjkklhflmfelpmmajbibkpmlcnej, which
    // scripts/install.sh allows in the native messaging manifest.
    ...(browser !== 'firefox' && {
      key: 'MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAnWsWtOvq7UawaFPWt61jKgTpkH8VCXm8Ik3+QHBhk9DgmhgxhqYelF13btYEo4EqQzDtYYUEqSyZM2chY8rrYsbsZo7xCHaUCj9skVKFVGXr400sMsO0dXssLPMM8PApfsRWiWMI9WAIVMOqa9l293QSPS0YN9vOUuuXBhfO80wgE1/KKKL1DADgzezuKdccwIPGKd9LmCuuaZ/SQAcqa25/25VwKW6jvQ+m5/BjTd0X+HG9EJtbdfWOzRQ/rkqOcVtqYwpncAtur0pNpMrxtBy4Nwgt8TxtvaN8dRkt5+h+YnwKBXuY9ccRv0hjkf/VwUl3WHZZgi/ae3Pi05XVDwIDAQAB',
    }),
    ...(browser === 'firefox' && {
      browser_specific_settings: {
        gecko: {
          id: 'nidm@tuzkituan',
          strict_min_version: '115.0',
          data_collection_permissions: { required: ['none'] },
        },
      },
    }),
  }),
});
