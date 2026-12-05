// Flat list of the style rules of a page for issues #199 and #305, from W3C CSS Syntax; no layout and no cascade.
export const cssRules = (html) => {
  const css = [...html.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)]
    .map((match) => match[1])
    .join("\n")
    .replace(/\/\*[\s\S]*?\*\//g, "");
  // The innermost blocks only, thus a rule in an @media block is in the list without its query.
  return [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((match) => ({
    selector: match[1].trim(),
    body: match[2],
  }));
};
