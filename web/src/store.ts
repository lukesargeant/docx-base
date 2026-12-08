// The open document, kept in this browser's IndexedDB (database `docx-base`,
// store `docs`, key `current`) so a reload brings it back. Not used when
// embedded: the host owns storage there.

const DB = 'docx-base';
const STORE = 'docs';

function db(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(STORE);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

export interface Saved {
  name: string;
  bytes: Uint8Array;
}

export async function load(): Promise<Saved | null> {
  try {
    const d = await db();
    return await new Promise((resolve) => {
      const req = d.transaction(STORE).objectStore(STORE).get('current');
      req.onsuccess = () => {
        const v = req.result as { name?: unknown; bytes?: unknown } | undefined;
        resolve(v && typeof v.name === 'string' && v.bytes instanceof Uint8Array ? { name: v.name, bytes: v.bytes } : null);
      };
      req.onerror = () => resolve(null);
    });
  } catch {
    return null;
  }
}

export async function save(s: Saved): Promise<void> {
  try {
    const d = await db();
    await new Promise<void>((resolve) => {
      const tx = d.transaction(STORE, 'readwrite');
      tx.objectStore(STORE).put({ name: s.name, bytes: s.bytes }, 'current');
      tx.oncomplete = () => resolve();
      tx.onerror = () => resolve();
    });
  } catch {
    // Private windows can refuse storage; the editor still works.
  }
}
