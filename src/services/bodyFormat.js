export function formType(contentType = "") {
  const type = contentType.split(";", 1)[0].trim().toLowerCase();
  return type === "application/x-www-form-urlencoded" || type === "multipart/form-data" ? type : "";
}

// Format the original tokens so large integer IDs, repeated keys and numeric precision survive.
export function formatJson(text) {
  try {
    JSON.parse(text);
  } catch {
    return null;
  }
  const tokens = text.match(/"(?:\\.|[^"\\])*"|[{}\[\],:]|[^\s{}\[\],:"]+/g) || [];
  let depth = 0;
  const output = [];
  const newline = () => "\n" + "  ".repeat(depth);
  for (const [index, token] of tokens.entries()) {
    if (token === "{" || token === "[") {
      output.push(token);
      depth++;
      if (!["}", "]"].includes(tokens[index + 1])) output.push(newline());
    } else if (token === "}" || token === "]") {
      depth--;
      if (!["{", "["].includes(tokens[index - 1])) output.push(newline());
      output.push(token);
    } else if (token === ",") {
      output.push(",", newline());
    } else if (token === ":") {
      output.push(": ");
    } else {
      output.push(token.startsWith('"') ? JSON.stringify(JSON.parse(token)) : token);
    }
  }
  return output.join("");
}

export function isStructuredJson(value) {
  if (typeof value !== "string" || !/^\s*[[{]/.test(value)) return false;
  try {
    JSON.parse(value);
    return true;
  } catch {
    return false;
  }
}

function displayValue(text) {
  return /^[\s]*[[{]/.test(text) ? formatJson(text) ?? text : text;
}

export async function parseFormBody(body, contentType) {
  if (formType(contentType) === "application/x-www-form-urlencoded") {
    return Array.from(new URLSearchParams(body), ([key, value]) => ({ key, value: displayValue(value) }));
  }
  const marker = "[二进制内容 · Base64]\n";
  const bytes = body.startsWith(marker)
    ? Uint8Array.from(atob(body.slice(marker.length)), (char) => char.charCodeAt(0))
    : body;
  const form = await new Response(bytes, { headers: { "Content-Type": contentType } }).formData();
  return Promise.all(Array.from(form, async ([key, part]) => {
    if (typeof part === "string") return { key, value: displayValue(part) };
    const data = new Uint8Array(await part.arrayBuffer());
    let content;
    try {
      content = displayValue(new TextDecoder("utf-8", { fatal: true }).decode(data));
    } catch {
      const chunks = [];
      for (let offset = 0; offset < data.length; offset += 8192) {
        chunks.push(String.fromCharCode(...data.subarray(offset, offset + 8192)));
      }
      content = `Base64\n${btoa(chunks.join(""))}`;
    }
    return { key, type: "file", value: `${part.name} · ${part.type || "application/octet-stream"} · ${part.size} B\n${content}` };
  }));
}
