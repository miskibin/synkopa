## Internationalization

Add a namespaced key to the English dictionary and matching entries to the
Polish, German, Russian, Spanish, French, and Simplified Chinese dictionaries under `src/i18n/`. Call `t(key, vars)`
at display or drawing time so language changes take effect immediately.

Register new dictionaries and engine display names in `src/lib/i18n.ts` and add
the language's native name to the selector in `src/views/Settings.tsx`.
