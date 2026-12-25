import { ask } from "@tauri-apps/plugin-dialog";
import { translate } from "../i18n";
import { useApp } from "../state/store";
import { backendError } from "./backend";

/**
 * The native core refuses to replace files the user was not asked about (src-tauri/src/overwrite.rs,
 * `filesExist` with their names).
 */

/** The existing files a command refused to replace, or null for any other error. */
function refusedNames(err: unknown): string[] | null {
  const { reason } = backendError(err);
  const names: unknown = reason?.code === "filesExist" ? reason.params?.names : null;
  return Array.isArray(names) && names.length > 0 ? names.map(String) : null;
}

/**
 * Runs `write` with the names of the existing files it may replace (at first `confirmed`: the ones
 * the user already agreed to). When it refuses,
 * the user is asked; null when they decline (nothing was written). `wanted` false: declined unasked.
 */
export async function writeAsking<T>(
  write: (overwrite: string[]) => Promise<T>,
  { confirmed = [], wanted = () => true }: { confirmed?: string[]; wanted?: () => boolean } = {},
): Promise<{ value: T; overwrite: string[] } | null> {
  const overwrite = [...confirmed];
  for (;;) {
    try {
      return { value: await write([...overwrite]), overwrite };
    } catch (err) {
      const names = refusedNames(err)?.filter((n) => !overwrite.includes(n));
      if (!names?.length) throw err;
      if (!wanted() || !(await askReplace(names))) return null;
      overwrite.push(...names);
    }
  }
}

function askReplace(names: string[]): Promise<boolean> {
  const t = (key: Parameters<typeof translate>[1], params?: Parameters<typeof translate>[2]) => translate(useApp.getState().lang, key, params);
  return ask(t("overwrite.body", { files: names.join("\n") }), { title: t("overwrite.title"), kind: "warning", okLabel: t("overwrite.ok"), cancelLabel: t("overwrite.cancel") });
}
