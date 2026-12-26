import { createSignal } from './reactive';
import { en } from '../i18n/en';
import { pl } from '../i18n/pl';
import { names as fxNames } from '../i18n/names-fx';
import { names as synthNames, plNames } from '../i18n/names-synth';

export type Lang = 'en' | 'pl' | 'de' | 'ru' | 'es';
const LANGS: Record<Lang, true> = { en: true, pl: true, de: true, ru: true, es: true };
type Dict = Record<keyof typeof en, string>;

const dictionaries: Partial<Record<Lang, Dict>> = { en, pl };
// Engine-owned names are translated for display only; unknown and user-given names pass through.
const names: Partial<Record<Lang, Record<string, string>>> = {
  en: { ...fxNames, ...synthNames }, pl: plNames,
};
const pending = new Map<Lang, Promise<void>>();
const [dictEpoch, setDictEpoch] = createSignal(0);

/** Load a lazy locale dictionary (`de` / `ru` / `es`) if not already resident. Failures fall back to English and clear `pending` for retry. */
export function loadLang(value: Lang): Promise<void> {
  if (dictionaries[value]) return Promise.resolve();
  let p = pending.get(value);
  if (!p) {
    const load = value === 'de'
      ? Promise.all([import('../i18n/de'), import('../i18n/names-de')]).then(([d, n]) => { dictionaries.de = d.de; names.de = n.names; })
      : value === 'ru'
        ? Promise.all([import('../i18n/ru'), import('../i18n/names-ru')]).then(([d, n]) => { dictionaries.ru = d.ru; names.ru = n.names; })
        : Promise.all([import('../i18n/es'), import('../i18n/names-es')]).then(([d, n]) => { dictionaries.es = d.es; names.es = n.names; });
    p = load.then(
      () => { pending.delete(value); setDictEpoch(v => v + 1); },
      err => { pending.delete(value); console.warn('[wave] failed to load locale', value, err); },
    );
    pending.set(value, p);
  }
  return p;
}

export function parseLang(value: unknown): Lang {
  return typeof value === 'string' && Object.hasOwn(LANGS, value) ? value as Lang : 'en';
}

export const dateLocale = () => lang() === 'en' ? 'en-GB' : lang();
const pluralRules: Partial<Record<Lang, Intl.PluralRules>> = {};
export const pluralForm = (n: number) => {
  const l = lang();
  return (pluralRules[l] ??= new Intl.PluralRules(l)).select(n);
};

export type TranslationKey = keyof typeof en;

const [langSignal, setLangSignal] = createSignal<Lang>('en');
/** Current language; also notifies reactive canvas/graph effects when a lazy dictionary finishes loading. */
export const lang = (): Lang => { dictEpoch(); return langSignal(); };
/** Cache key combining language and dictionary readiness so offscreen layers don't pin fallback English labels. */
export const langReadyKey = (): string => { const l = lang(); return dictionaries[l] ? l : `${l}:fallback`; };

/** Resolves once the currently selected language's dictionary is loaded (or falls back to English on failure). */
export function langReady(): Promise<void> {
  return loadLang(langSignal());
}

export function setLang(value: Lang): void {
  setLangSignal(value);
  if (typeof document !== 'undefined') document.documentElement.lang = value;
  if (!dictionaries[value]) void loadLang(value);
}

export function t(key: TranslationKey, vars: Record<string, string | number> | undefined = undefined): string {
  const l = lang();
  const dict = dictionaries[l] ?? en;
  const text: string = dict[key];
  // Literal labels (including untranslated placeholders when values are absent)
  // need neither an empty arguments object nor a regex/callback on every redraw.
  if (vars === undefined && typeof text === 'string') return text;
  const values = vars === undefined ? {} : vars;
  return text.replace(/\{([^{}]+)\}/g, (match, name: string) =>
    Object.prototype.hasOwnProperty.call(values, name) ? String(values[name]) : match);
}

export function tName(name: string): string {
  const l = lang();
  const dictionary = names[l] ?? names.en!;
  return Object.hasOwn(dictionary, name) ? dictionary[name] : name;
}
