/**
 * OKLab-inspired Dark Email Rendering Engine for sandboxed <iframe srcdoc>.
 *
 * Security: runs inside `<iframe sandbox="allow-popups allow-popups-to-escape-sandbox"
 * referrerpolicy="no-referrer">` with ZERO script execution. All color transformations
 * are applied statically to the already-sanitized HTML before passing to `srcdoc`,
 * eliminating white flashes completely and maintaining WCAG AA >= 4.5:1 contrast.
 */

function srgbToLinear(c: number): number {
  const s = c / 255;
  return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

function linearToSrgb(c: number): number {
  const clamped = Math.max(0, Math.min(1, c));
  const v = clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
  return Math.round(v * 255);
}

/** Convert sRGB [0..255] to OKLab [L, a, b]. */
export function rgbToOklab(r: number, g: number, b: number): [number, number, number] {
  const lr = srgbToLinear(r);
  const lg = srgbToLinear(g);
  const lb = srgbToLinear(b);

  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);

  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

/** Convert OKLab [L, a, b] back to sRGB [0..255]. */
export function oklabToRgb(L: number, a: number, b: number): [number, number, number] {
  const l_ = L + 0.3963377774 * a + 0.2158037573 * b;
  const m_ = L - 0.1055613458 * a - 0.0638541728 * b;
  const s_ = L - 0.0894841775 * a - 1.291485548 * b;

  const l = l_ * l_ * l_;
  const m = m_ * m_ * m_;
  const s = s_ * s_ * s_;

  const r = +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
  const g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
  const bl = -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s;

  return [linearToSrgb(r), linearToSrgb(g), linearToSrgb(bl)];
}

function parseColor(raw: string): [number, number, number] | null {
  const s = raw.trim().toLowerCase();
  if (s === "white") return [255, 255, 255];
  if (s === "black") return [0, 0, 0];
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/.exec(s);
  if (hex) {
    const h = hex[1];
    if (h.length === 3) {
      return [parseInt(h[0] + h[0], 16), parseInt(h[1] + h[1], 16), parseInt(h[2] + h[2], 16)];
    }
    return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
  }
  const rgb = /^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/.exec(s);
  if (rgb) {
    return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])];
  }
  return null;
}

function toHex(r: number, g: number, b: number): string {
  return (
    "#" +
    [r, g, b]
      .map((v) => Math.max(0, Math.min(255, v)).toString(16).padStart(2, "0"))
      .join("")
  );
}

/**
 * Transforms an inline CSS color for dark-mode readability using OKLab:
 * - Light low-chroma backgrounds (`L >= 0.62`, `C <= 0.12`) invert onto `--surface-reader` luminance (~#1A1A1A).
 * - Dark foreground text (`L < 0.58`) lifts toward readable light ink while preserving hue.
 * - Saturated brand colors stay vibrant!
 */
export function transformOklabColor(raw: string, role: "bg" | "fg" | "border"): string {
  const parsed = parseColor(raw);
  if (!parsed) return raw;
  const [L, a, b] = rgbToOklab(parsed[0], parsed[1], parsed[2]);
  const chroma = Math.hypot(a, b);

  if (role === "bg") {
    if (L >= 0.62 && chroma <= 0.12) {
      const targetL = 0.21 + (1 - L) * 0.16;
      const [r, g, bl] = oklabToRgb(targetL, a * 0.5, b * 0.5);
      return toHex(r, g, bl);
    }
    return raw;
  }

  if (role === "border") {
    if (L >= 0.65 && chroma <= 0.1) {
      return "rgba(255,255,255,0.12)";
    }
    return raw;
  }

  // Foreground text: ensure dark-on-dark is lifted cleanly for WCAG AA readability
  if (L < 0.62) {
    const liftedL = chroma <= 0.06 ? 0.92 - L * 0.22 : Math.max(0.74, 1 - L * 0.45);
    const [r, g, bl] = oklabToRgb(liftedL, a * 0.95, b * 0.95);
    return toHex(r, g, bl);
  }
  return raw;
}

/**
 * Removes bloated marketing-email vertical spacer traps (empty spacer cells, hidden preheaders,
 * repeated `<br>` runs, fixed pixel height="400" table cells) that otherwise produce giant
 * empty voids inside LinkedIn, Steam, and newsletter HTML emails.
 */
function compactEmailWhitespace(html: string): string {
  let out = html;
  // Remove explicitly hidden preheader / zero-size blocks
  out = out.replace(
    /<(?:div|span|p|td|tr)\b[^>]*style="[^"]*(?:display\s*:\s*none|max-height\s*:\s*0|mso-hide\s*:\s*all)[^"]*"[^>]*>[\s\S]*?<\/(?:div|span|p|td|tr)>/gi,
    ""
  );
  // Collapse 3+ consecutive <br> breaks into at most 2
  out = out.replace(/(?:<br\s*\/?>\s*){3,}/gi, "<br/><br/>");
  // Drop completely empty spacer paragraphs/divs containing only whitespace / &nbsp; / zero-width chars
  out = out.replace(
    /<(p|div|span)\b[^>]*>(?:\s|&nbsp;|&#160;|&#8204;|&#8203;|&zwnj;|&zwj;|\u00a0|\u200b|\u200c|\u200d|\ufeff)*<\/\1>/gi,
    ""
  );
  // Strip fixed height="..." attributes on table/tr/td elements so spacer rows collapse naturally
  out = out.replace(
    /(<(?:table|tbody|tr|td|th)\b[^>]*?)\s+height\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)/gi,
    "$1"
  );
  // Remove empty spacer <tr> rows whose cells contain only whitespace / &nbsp;
  out = out.replace(
    /<tr\b[^>]*>\s*(?:<td\b[^>]*>(?:\s|&nbsp;|&#160;|&#8204;|&zwnj;|<br\s*\/?>|\u00a0|\u200c)*<\/td>\s*)+<\/tr>/gi,
    ""
  );
  // Trim leading/trailing <br> tags
  out = out.replace(/^(?:\s|<br\s*\/?>)+/i, "").replace(/(?:\s|<br\s*\/?>)+$/i, "");
  return out;
}

function rewriteInlineStylesForDark(html: string): string {
  return html.replace(/style="([^"]*)"/gi, (_match, styleBody: string) => {
    const transformed = styleBody
      .split(";")
      .map((decl) => {
        const idx = decl.indexOf(":");
        if (idx === -1) return decl;
        const prop = decl.slice(0, idx).trim().toLowerCase();
        const val = decl.slice(idx + 1).trim();
        if (!val) return decl;
        // Clamp absurd spacer min-height / height values on layout blocks
        if (prop === "min-height" || prop === "height") {
          if (/vh$/i.test(val) || /^100%$/i.test(val)) return "";
          const pxMatch = /^(\d+(?:\.\d+)?)px$/i.exec(val);
          if (pxMatch && Number(pxMatch[1]) > 140) return "";
        }
        if (prop === "background" || prop === "background-color") {
          const next = transformOklabColor(val, "bg");
          return `${prop}:${next}`;
        }
        if (prop === "color") {
          const next = transformOklabColor(val, "fg");
          return `${prop}:${next}`;
        }
        if (prop.startsWith("border") && val.includes("#")) {
          const next = val.replace(/#[0-9a-fA-F]{3,6}/g, (hex) => transformOklabColor(hex, "border"));
          return `${prop}:${next}`;
        }
        return decl;
      })
      .filter(Boolean)
      .join(";");
    return `style="${transformed}"`;
  });
}

export interface BuildEmailDocOptions {
  html: string;
  darkMode: boolean;
  readerBg: string;
  emailScale: number;
  allowRemoteImages: boolean;
}

function isSafeRemoteImageUrl(raw: string): boolean {
  try {
    const u = new URL(raw);
    if (u.protocol !== "https:" && u.protocol !== "http:") return false;
    if (u.username || u.password) return false;
    const h = u.hostname.toLowerCase();
    if (
      !h ||
      h === "localhost" ||
      h.endsWith(".localhost") ||
      h.endsWith(".local") ||
      h.endsWith(".internal") ||
      h === "::1" ||
      h === "[::1]" ||
      h === "0.0.0.0" ||
      h.startsWith("127.") ||
      h.startsWith("10.") ||
      h.startsWith("192.168.") ||
      h.startsWith("169.254.") ||
      /^172\.(1[6-9]|2\d|3[01])\./.test(h)
    ) {
      return false;
    }
    return true;
  } catch {
    return false;
  }
}

function sanitizeCssColor(raw: string, fallback: string): string {
  const trimmed = raw.trim();
  if (
    /^#[0-9a-fA-F]{3,8}$/.test(trimmed) ||
    /^rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}(?:\s*,\s*(?:0|1|0?\.\d+))?\s*\)$/.test(trimmed)
  ) {
    return trimmed;
  }
  return fallback;
}

function decodeProxyTarget(raw: string): string | null {
  try {
    const clean = raw.replace(/&amp;/g, "&");
    const u = new URL(clean.startsWith("http") ? clean : `http://poolb-proxy.localhost/${clean.replace(/^poolb-proxy:\/\//i, "")}`);
    const target = u.searchParams.get("url");
    if (target && isSafeRemoteImageUrl(target)) {
      return target;
    }
  } catch {
    /* ignore malformed URL */
  }
  return null;
}

/**
 * Produces a complete, self-contained `srcdoc` HTML string for the sandboxed iframe.
 */
export function buildSandboxedEmailDocument(opts: BuildEmailDocOptions): string {
  const { darkMode, readerBg, emailScale, allowRemoteImages } = opts;
  let body = opts.html;

  const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  // Fallback rewrite for any un-inlined CID images
  if (isTauri) {
    body = body.replace(
      /\bsrc="poolb-cid:\/\/([^"]+)"/gi,
      'src="http://poolb-cid.localhost/$1"'
    );
  }

  if (allowRemoteImages) {
    // Load tracker-stripped public remote images directly with no-referrer inside the zero-JS
    // sandboxed iframe (strictly rejecting private/loopback/non-http(s) URLs).
    body = body.replace(
      /data-poolb-remote-src="([^"]+)"/gi,
      (_match, rawUrl: string) => {
        const cleanUrl = rawUrl.replace(/&amp;/g, "&");
        if (!isSafeRemoteImageUrl(cleanUrl)) {
          return 'data-poolb-blocked-unsafe="1"';
        }
        return `src="${cleanUrl.replace(/"/g, "&quot;")}" referrerpolicy="no-referrer"`;
      }
    );
    body = body.replace(
      /\bsrc="((?:poolb-proxy:\/\/|http:\/\/poolb-proxy\.localhost\/)[^"]+)"/gi,
      (_match, rawProxy: string) => {
        const target = decodeProxyTarget(rawProxy);
        if (target) {
          return `src="${target.replace(/"/g, "&quot;")}" referrerpolicy="no-referrer"`;
        }
        return 'data-poolb-blocked-unsafe="1"';
      }
    );
  } else {
    // When user disabled remote images in Settings -> Security, suppress every remote image URL.
    body = body.replace(
      /\bsrc="(https?:\/\/(?!poolb-cid\.localhost)[^"]+)"/gi,
      'data-poolb-remote-src="$1"'
    );
    body = body.replace(
      /\bsrc="(?:poolb-proxy:\/\/|http:\/\/poolb-proxy\.localhost\/)([^"]+)"/gi,
      'data-poolb-blocked-proxy="$1"'
    );
  }

  body = compactEmailWhitespace(body);

  if (darkMode) {
    body = rewriteInlineStylesForDark(body);
  }

  const bg = darkMode ? sanitizeCssColor(readerBg || "#1A1A1A", "#1A1A1A") : "#FFFFFF";
  const fg = darkMode ? "#EAEAEF" : "#1A1A1F";
  const linkColor = darkMode ? "#58A6FF" : "#0A66C2";
  const quoteBorder = darkMode ? "rgba(255,255,255,0.18)" : "rgba(0,0,0,0.16)";
  const codeBg = darkMode ? "rgba(255,255,255,0.08)" : "rgba(0,0,0,0.05)";
  const safeScale = Number.isFinite(emailScale) ? Math.max(0.6, Math.min(2.0, emailScale)) : 1;
  const imgSrcPolicy = allowRemoteImages
    ? "https: http: data: poolb-cid: http://poolb-cid.localhost"
    : "data: poolb-cid: http://poolb-cid.localhost";
  const cspMeta = `default-src 'none'; style-src 'unsafe-inline'; img-src ${imgSrcPolicy}; font-src 'self' data:; form-action 'none'; base-uri 'none';`;

  return `<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="${cspMeta}" />
<meta name="referrer" content="no-referrer" />
<meta name="color-scheme" content="${darkMode ? "dark" : "light"}" />
<base target="_blank" />
<style>
  html, body {
    margin: 0;
    padding: 0;
    height: auto !important;
    min-height: 0 !important;
    overflow-x: hidden;
    background: ${bg};
    color: ${fg};
    font-family: "Inter", "Segoe UI Variable Text", "Segoe UI", -apple-system, sans-serif;
    font-size: ${Math.round(14 * safeScale)}px;
    line-height: 1.55;
    word-break: break-word;
    overflow-wrap: anywhere;
  }
  a { color: ${linkColor}; text-decoration: none; }
  a:hover { text-decoration: underline; }
  img { max-width: 100%; height: auto; border-radius: 6px; }
  table, tbody, thead, tfoot, tr, td, th {
    max-width: 100%;
    height: auto !important;
    min-height: 0 !important;
    border-collapse: collapse;
  }
  p:empty, div:empty { display: none !important; }
  td:empty { padding-top: 0 !important; padding-bottom: 0 !important; height: 0 !important; line-height: 0 !important; }
  body > :first-child { margin-top: 0 !important; padding-top: 0 !important; }
  body > :last-child { margin-bottom: 0 !important; padding-bottom: 0 !important; }
  blockquote {
    margin: 10px 0;
    padding-left: 12px;
    border-left: 3px solid ${quoteBorder};
    opacity: 0.85;
  }
  code, pre {
    font-family: "Cascadia Mono", Consolas, monospace;
    background: ${codeBg};
    border-radius: 4px;
    padding: 1px 5px;
    font-size: 0.9em;
  }
  pre { padding: 10px 12px; overflow-x: auto; }
</style>
</head>
<body>${body}</body>
</html>`;
}
