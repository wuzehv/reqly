import { StreamLanguage } from "@codemirror/language";

export const proxyRulesLanguage = StreamLanguage.define({
  name: "reqly-proxy-rules",
  languageData: { commentTokens: { line: "#" } },
  startState: () => ({ column: 0 }),
  token(stream, state) {
    if (stream.sol()) state.column = 0;
    if (stream.eatSpace()) return null;
    if (stream.peek() === "#") {
      stream.skipToEnd();
      return "lineComment";
    }
    stream.eatWhile(/\S/);
    state.column++;
    if (state.column > 2) return "invalid";
    const address = stream.current().replace(/^https?:\/\//i, "");
    if (/^(?:\d{1,3}\.){3}\d{1,3}(?:[:/]|$)|^\[[\da-f:]+\]|^[\da-f]*:[\da-f:]+$/i.test(address)) return "number";
    return state.column === 1 ? "typeName" : "string";
  },
});
