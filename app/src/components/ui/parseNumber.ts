/** A typed number (decimal comma accepted); null when it is not one, an emptied field included. */
export function parseNumber(raw: string): number | null {
  const v = Number(raw.replace(",", "."));
  return raw.trim() !== "" && Number.isFinite(v) ? v : null;
}
