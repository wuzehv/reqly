const historyLimit = 10;
const storageKey = (requestId) => `reqly-history:${requestId}`;

function readLegacyHistory(requestId) {
  return JSON.parse(localStorage.getItem(storageKey(requestId)) || "[]");
}

let historyDatabase;

function openHistoryDatabase() {
  historyDatabase ||= new Promise((resolve, reject) => {
    const opening = indexedDB.open("reqly-history", 2);
    opening.onupgradeneeded = ({ oldVersion }) => {
      if (!oldVersion) {
        opening.result.createObjectStore("entries", { keyPath: "id" });
        opening.result.createObjectStore("summaries", { keyPath: "id" })
          .createIndex("requestTime", ["requestId", "createdAt", "id"]);
        return;
      }
      const { transaction } = opening;
      const entries = transaction.objectStore("entries");
      const summaries = transaction.objectStore("summaries");
      const cursorRequest = summaries.index("requestTime").openKeyCursor(null, "prev");
      let requestId;
      let kept = 0;
      cursorRequest.onsuccess = () => {
        const cursor = cursorRequest.result;
        if (!cursor) return;
        if (cursor.key[0] !== requestId) {
          requestId = cursor.key[0];
          kept = 0;
        }
        if (kept++ >= historyLimit) {
          entries.delete(cursor.primaryKey);
          summaries.delete(cursor.primaryKey);
        }
        cursor.continue();
      };
    };
    opening.onsuccess = () => {
      const db = opening.result;
      db.onversionchange = () => {
        db.close();
        historyDatabase = null;
      };
      resolve(db);
    };
    opening.onerror = () => reject(opening.error);
  }).catch((error) => {
    historyDatabase = null;
    throw error;
  });
  return historyDatabase;
}

function summary(entry) {
  const { id, requestId, createdAt, response, error } = entry;
  return { id, requestId, createdAt, response: response ? { status: response.status } : null, error: Boolean(error) };
}

function requestRange(requestId) {
  return IDBKeyRange.bound([requestId], [requestId, []]);
}

function databaseResult(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

export async function readBrowserHistory(requestId) {
  if (localStorage.getItem(storageKey(requestId)) !== null) await changeBrowserHistory(requestId);
  const db = await openHistoryDatabase();
  const index = db.transaction("summaries").objectStore("summaries").index("requestTime");
  const entries = await databaseResult(index.getAll(requestRange(requestId)));
  return entries.reverse();
}

export async function readBrowserHistoryEntry(requestId, id) {
  const db = await openHistoryDatabase();
  const entry = await databaseResult(db.transaction("entries").objectStore("entries").get(id));
  return entry || readLegacyHistory(requestId).find((legacy) => legacy.id === id);
}

async function changeBrowserHistory(requestId, { entry, clear = false, removeId } = {}) {
  const legacy = clear ? [] : readLegacyHistory(requestId);
  const db = await openHistoryDatabase();
  await new Promise((resolve, reject) => {
    const transaction = db.transaction(["entries", "summaries"], "readwrite");
    const entries = transaction.objectStore("entries");
    const summaries = transaction.objectStore("summaries");
    transaction.oncomplete = resolve;
    transaction.onabort = () => reject(transaction.error);
    for (const record of entry ? [...legacy, entry] : legacy) {
      entries.put(record);
      summaries.put(summary(record));
    }
    const cursorRequest = summaries.index("requestTime").openKeyCursor(requestRange(requestId), "prev");
    let kept = 0;
    cursorRequest.onsuccess = () => {
      const cursor = cursorRequest.result;
      if (!cursor) return;
      if (clear || cursor.primaryKey === removeId || kept++ >= historyLimit) {
        entries.delete(cursor.primaryKey);
        summaries.delete(cursor.primaryKey);
      }
      cursor.continue();
    };
  });
  if (clear || legacy.length) localStorage.removeItem(storageKey(requestId));
}

export function saveBrowserHistory(entry) {
  return changeBrowserHistory(entry.requestId, { entry });
}

export async function clearBrowserHistory(requestId) {
  await changeBrowserHistory(requestId, { clear: true });
}

export function deleteBrowserHistoryEntry(requestId, id) {
  return changeBrowserHistory(requestId, { removeId: id });
}

export function historyRequestData(snapshot) {
  return snapshot?.version === 3 ? structuredClone(snapshot.parameters) : {};
}

export function captureHistoryParameters(request, resolve) {
  const rows = (items) => (items || []).map(({ key, value, enabled, type }) => ({
    key: enabled ? resolve(key) : key,
    value: enabled ? resolve(value) : value,
    enabled,
    ...(type ? { type } : {}),
  }));
  const { bodyType } = request;
  const body = ["json", "text", "binary"].includes(bodyType) ? resolve(request.body) : "";
  return {
    version: 3,
    parameters: {
      url: resolve(request.url),
      params: rows(request.params),
      bodyType,
      body,
      ...(bodyType === "form" ? { formBody: rows(request.formBody) } : {}),
      ...(bodyType === "formdata" ? { formData: rows(request.formData) } : {}),
    },
  };
}
