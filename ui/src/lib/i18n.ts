import { createSignal } from './reactive';
import { en } from '../i18n/en';
import { de } from '../i18n/de';
import { ru } from '../i18n/ru';
import { names as deNames } from '../i18n/names-de';
import { names as ruNames } from '../i18n/names-ru';
import { pl } from '../i18n/pl';
import { names as fxNames } from '../i18n/names-fx';
import { names as synthNames, plNames } from '../i18n/names-synth';

const dictionaries = { en, pl, de, ru };
export type Lang = keyof typeof dictionaries;

export function parseLang(value: unknown): Lang {
  return typeof value === 'string' && Object.hasOwn(dictionaries, value) ? value as Lang : 'en';
}

export const dateLocale = () => lang() === 'en' ? 'en-GB' : lang();
const pluralRules = {
  en: new Intl.PluralRules('en'), pl: new Intl.PluralRules('pl'),
  de: new Intl.PluralRules('de'), ru: new Intl.PluralRules('ru'),
};
export const pluralForm = (n: number) => pluralRules[lang()].select(n);

export type TranslationKey = keyof typeof en;

const [lang, setLangSignal] = createSignal<Lang>('en');
export { lang };

export function setLang(value: Lang): void {
  setLangSignal(value);
  if (typeof document !== 'undefined') document.documentElement.lang = value;
}

export function t(key: TranslationKey, vars: Record<string, string | number> = {}): string {
  const text: string = dictionaries[lang()][key];
  return text.replace(/\{([^{}]+)\}/g, (match, name: string) =>
    Object.prototype.hasOwnProperty.call(vars, name) ? String(vars[name]) : match);
}

// Engine-owned names are translated for display only; unknown and user-given names pass through.
const names: Record<Lang, Record<string, string>> = {
  en: { ...fxNames, ...synthNames }, pl: plNames, de: deNames, ru: ruNames,
};

export function tName(name: string): string {
  const dictionary = names[lang()];
  return Object.hasOwn(dictionary, name) ? dictionary[name] : name;
}
