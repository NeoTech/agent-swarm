// Edge refusal of GitHub runner secrets (NeoTech/agent-swarm#304, stage 2, condition C7 of docs/decisions/304-runner-enrolment.md): a PEM private key (RFC 7468, sections 10 and 11), the registration token form of the GitHub OpenAPI examples (`authentication-token`), and an encoded JIT config (base64 of a JSON object with the runner files `.runner` and `.credentials`; stage 1 on #304); RFC 4648 (base64 and base64url).

/**
 * The header line of a PEM private key: `PRIVATE KEY` and `ENCRYPTED PRIVATE
 * KEY` of RFC 7468, and the older labels such as `RSA PRIVATE KEY`,
 * `EC PRIVATE KEY` and `OPENSSH PRIVATE KEY`. The header alone is enough:
 * the broker refuses the text before it reads the key.
 */
export const PEM_PRIVATE_KEY_SOURCE = "-----BEGIN [A-Z0-9 ]{0,40}PRIVATE KEY-----";

/**
 * The form of a GitHub registration or remove token. GitHub does not document
 * a form. The two examples of the OpenAPI description
 * (`components.examples.authentication-token` and `-2`) are 29 characters of
 * `A-Z` and `0-9`. A text of that length with no letter or digit next to it,
 * and with at least one letter and one digit, has this form.
 */
export const REGISTRATION_TOKEN_SOURCE =
  "(?<![A-Za-z0-9])(?=[A-Z0-9]{0,28}[0-9])(?=[A-Z0-9]{0,28}[A-Z])[A-Z0-9]{29}(?![A-Za-z0-9])";

/** The two JSON keys of a JIT config that hold the runner identity and its credentials (stage 1 on #304). */
const JIT_KEYS = ['".runner"', '".credentials"'] as const;
/** The same keys in clear JSON, for a JIT config that was decoded before it was sent. The CLI uses the same space set. */
const JIT_KEY_RES = [/"\.runner"[ \t\r\n]*:/, /"\.credentials"[ \t\r\n]*:/] as const;
/** The shortest run of base64 characters that the check decodes. */
const MIN_BASE64_RUN = 16;

function isBase64Char(code: number): boolean {
  return (
    (code >= 0x41 && code <= 0x5a) || // A-Z
    (code >= 0x61 && code <= 0x7a) || // a-z
    (code >= 0x30 && code <= 0x39) || // 0-9
    code === 0x2b || // +
    code === 0x2f || // /
    code === 0x5f || // _
    code === 0x2d || // -
    code === 0x3d // =
  );
}

/** Space, tab, CR and LF: a wrapped block. The CLI uses the same set. */
function isRunSpace(code: number): boolean {
  return code === 0x20 || code === 0x09 || code === 0x0d || code === 0x0a;
}

/** The decoded bytes of `run` from `offset`, as a Latin-1 text, or "" when nothing is left. It never throws. */
function decodeFrom(run: string, offset: number): string {
  const tail = run.slice(offset);
  const usable = tail.slice(0, tail.length - (tail.length % 4));
  if (usable.length === 0) return "";
  try {
    return atob(usable.replaceAll("-", "+").replaceAll("_", "/"));
  } catch {
    return "";
  }
}

/**
 * True if `text` holds an encoded JIT config, or one that was decoded.
 *
 * A run is a sequence of base64 or base64url characters, with spaces and
 * line ends in it (a wrapped block); `=` is removed. Each run of 16 or more
 * characters is decoded from each of the four offsets, so a word of base64
 * characters before the config cannot hide it. The two keys can be in
 * different runs: a config that a quote mark, a `\/` escape or another
 * character cuts into parts is still found. A plain scan, no regular
 * expression, so a long run cannot exhaust the stack. The cost is linear in
 * the text length.
 */
export function holdsJitConfig(text: string): boolean {
  if (JIT_KEY_RES.every((re) => re.test(text))) return true;
  const found = JIT_KEYS.map(() => false);
  /** Decode the run `text[start, end)` and mark the keys in it; true when both keys are found. */
  const check = (start: number, end: number): boolean => {
    if (end - start >= MIN_BASE64_RUN) {
      const run = text.slice(start, end).replace(/[ \t\r\n=]/g, "");
      for (let offset = 0; offset < 4; offset++) {
        const decoded = decodeFrom(run, offset);
        JIT_KEYS.forEach((key, i) => {
          if (decoded.includes(key)) found[i] = true;
        });
      }
    }
    return found.every(Boolean);
  };
  let start = -1;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (isBase64Char(code)) {
      if (start < 0) start = i;
    } else if (start >= 0 && !isRunSpace(code)) {
      if (check(start, i)) return true;
      start = -1;
    }
  }
  return start >= 0 && check(start, text.length);
}
