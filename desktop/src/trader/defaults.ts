// The agent panel's starting values, kept on this computer. Settings ›
// Trading edits them; a missing or unreadable store falls back to the
// built-in defaults.
import { defaultForm, type RunForm } from './run-form';

const KEY = 'ant-trader-defaults';

export function loadDefaults(): RunForm {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (!saved || typeof saved !== 'object') return defaultForm;
    // Keep only known keys whose type matches, so an old or edited value cannot break the form.
    const form = { ...defaultForm };
    for (const key of Object.keys(defaultForm) as (keyof RunForm)[]) {
      if (typeof saved[key] === typeof defaultForm[key])
        (form as Record<string, unknown>)[key] = saved[key];
    }
    return form;
  } catch {
    return defaultForm;
  }
}

/** Returns false when the browser refuses to store it (the values still apply for now). */
export function saveDefaults(form: RunForm): boolean {
  try {
    localStorage.setItem(KEY, JSON.stringify(form));
    return true;
  } catch {
    return false;
  }
}
