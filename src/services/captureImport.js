import { formType } from "./bodyFormat.js";

export function requestDataFromCapture(capture, pair) {
  const raw = capture.requestBody || "";
  const encoded = /^\[([^\r\n]+) · Base64\]\n[A-Za-z0-9+/]+=*$/.exec(raw);
  const capturedHeaders = capture.requestHeaders || [];
  const ignored = new Set([
    "host", "content-length", "transfer-encoding", "connection", "keep-alive",
    "proxy-connection", "proxy-authorization", "te", "trailer", "upgrade", "expect",
  ]);
  for (const [name, value] of capturedHeaders) {
    if (name.toLowerCase() === "connection") {
      for (const token of value.split(",")) ignored.add(token.trim().toLowerCase());
    }
  }
  // Captured bodies are already decompressed unless the preview carries the original encoding.
  if (!encoded || encoded[1] === "二进制内容") ignored.add("content-encoding");
  const headers = capturedHeaders.filter(([name]) => !ignored.has(name.toLowerCase()))
    .map(([name, value]) => pair(name, value));
  const contentType = headers.find(({ key }) => key.toLowerCase() === "content-type")?.value || "";
  const params = [...new URL(capture.url).searchParams].map(([name, value]) => pair(name, value));
  const request = {
    method: capture.method,
    headers,
    params: params.length ? params : [pair()],
  };
  if (headers.some(({ key }) => key.toLowerCase() === "cookie")) request.cookieMode = "manual";
  if (!raw) return request;
  if (encoded) return { ...request, bodyType: "binary" };
  if (formType(contentType) === "application/x-www-form-urlencoded") {
    const fields = [...new URLSearchParams(raw)];
    if (fields.length && fields.every(([name]) => name)) {
      return { ...request, bodyType: "form", formBody: fields.map(([name, value]) => pair(name, value)) };
    }
  }
  const mediaType = contentType.split(";", 1)[0].trim().toLowerCase();
  const bodyType = mediaType.endsWith("/json") || mediaType.endsWith("+json") ? "json" : "text";
  return { ...request, bodyType, body: raw, bodies: { json: "", text: "", binary: "", [bodyType]: raw } };
}
