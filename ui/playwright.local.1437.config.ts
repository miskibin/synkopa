import base from './playwright.config';
/** Local e2e runs against a self-started vite (no pnpm wrapper — the runner's webServer teardown
 *  hangs on this machine and kills the run after the report). Start the server, then:
 *  `pnpm exec playwright test --config=playwright.local.config.ts`. */
export default {
  ...base,
  use: { ...base.use, baseURL: 'http://localhost:1437' },
  webServer: undefined,
};
