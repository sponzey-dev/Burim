export const unsafeLink = /[\\\x00-\x1f\x7f\u2028-\u202e\u2066-\u2069]/;

export function webTarget(raw) {
  if (unsafeLink.test(raw) || !/^https?:\/\/[^/\s?#]/i.test(raw)) return;
  try {
    const url = new URL(raw);
    if (!url.username && !url.password && url.hostname) return { web: url.href };
  } catch {
    return;
  }
}

// A literal percent before a file extension is common in local file names.
// Keep file: URIs strict and decode escaped file names exactly once.
export function decodeLocalPath(text) {
  return decodeURIComponent(text.replace(/%(?=\.)/g, "%25"));
}
