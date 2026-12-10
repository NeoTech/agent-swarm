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
/** The same keys in clear JSON, for a JIT config that was decoded before it was sent. */
const JIT_KEY_RES = [/"\.runner"\s*:/, /"\.credentials"\s*:/] as const;
/**
 * A run of base64 or base64url characters. Spaces and line ends can split a
 * run (a wrapped block), so they are part of it and are removed before the
 * decode. Padding `=` is removed too. The shortest run that can hold both
 * keys is longer than 16 characters.
 */
const BASE64_RUN_RE = /[A-Za-z0-9+/_\-=][A-Za-z0-9+/_\-=\s]{15,}/g;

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

function holdsJitKeys(decoded: string): boolean {
  return JIT_KEYS.every((key) => decoded.includes(key));
}

/**
 * True if `text` holds an encoded JIT config, or one that was decoded. Each
 * run of base64 characters is decoded from each of the four offsets, so a
 * run that starts with other base64 characters (a word before the config)
 * cannot hide it. The cost is linear in the text length.
 */
export function holdsJitConfig(text: string): boolean {
  if (JIT_KEY_RES.every((re) => re.test(text))) return true;
  for (const match of text.matchAll(BASE64_RUN_RE)) {
    const run = match[0].replace(/[\s=]/g, "");
    for (let offset = 0; offset < 4; offset++) if (holdsJitKeys(decodeFrom(run, offset))) return true;
  }
  return false;
}
