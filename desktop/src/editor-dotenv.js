// Tokenize assignments as text, including quoted hashes. Values are never expanded.
export const dotenv = {
  name: "dotenv",
  startState: () => ({ quote: null, value: false }),
  token(input, state) {
    if (input.sol() && !state.quote) state.value = false;
    if (!state.quote) {
      if (input.eatSpace()) return null;
      if (input.eat("#")) {
        input.skipToEnd();
        return "comment";
      }
      if (!state.value) {
        if (input.match(/^export(?=\s)/)) return "keyword";
        if (input.match(/^[\w.-]+(?=\s*=)/)) return "propertyName";
        state.value = input.next() === "=";
        return null;
      }
      state.quote = input.eat(/['"]/) || null;
    }
    while (!input.eol()) {
      if (!state.quote && input.peek() === "#") break;
      const ch = input.next();
      if (ch === "\\") input.next();
      else if (ch === state.quote) {
        state.quote = null;
        break;
      }
    }
    return "string";
  },
};
