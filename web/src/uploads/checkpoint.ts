/**
 * 分片续传的 checkpoint。
 *
 * 只存**原始值**，绝不存 `File`：ali-oss 会原地改写传进去的对象，
 * 把它写进 IndexedDB 会存下一个被改过的怪物（#9 的调研结论）。
 *
 * 同一性靠 `(name, size, lastModified)` 三元组判定——用户重新选中同一个文件时，
 * 这三样必须完全一致才允许续传。
 */

export interface DonePart {
  number: number
  etag: string
}

export interface Checkpoint {
  uploadId: string
  /** 后端的上传记录 id（`/api/uploads/{id}/credentials` 用它续签 STS）。 */
  serverUploadId: string
  /** OSS 上的对象 key（与后端上传记录绑定，续传时必须保持同一个）。 */
  objectKey: string
  bucket: string
  /** 标准地域 ID（如 `cn-chengdu`），给 ali-oss 时再换算前缀。 */
  region: string
  name: string
  size: number
  lastModified: number
  partSize: number
  doneParts: DonePart[]
  savedAt: number
}

export interface FileFingerprint {
  name: string
  size: number
  lastModified: number
}

export function fingerprintOf(file: FileFingerprint): string {
  return `${file.name}\u0000${file.size}\u0000${file.lastModified}`
}

export function matches(checkpoint: Checkpoint, file: FileFingerprint): boolean {
  return (
    checkpoint.name === file.name &&
    checkpoint.size === file.size &&
    checkpoint.lastModified === file.lastModified
  )
}

/** 旧版本存下的 checkpoint 可能缺少续传所需的字段，不能拿来直接续传。 */
export function isResumable(checkpoint: Checkpoint): boolean {
  return (
    typeof checkpoint.uploadId === 'string' &&
    checkpoint.uploadId.length > 0 &&
    typeof checkpoint.serverUploadId === 'string' &&
    checkpoint.serverUploadId.length > 0 &&
    typeof checkpoint.objectKey === 'string' &&
    checkpoint.objectKey.length > 0 &&
    typeof checkpoint.bucket === 'string' &&
    checkpoint.bucket.length > 0 &&
    typeof checkpoint.region === 'string' &&
    checkpoint.region.length > 0
  )
}

const DB_NAME = 'home-storage-uploads'
const STORE_NAME = 'checkpoints'
const DB_VERSION = 1

function openDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION)
    request.onupgradeneeded = () => {
      const db = request.result
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME, { keyPath: 'uploadId' })
      }
    }
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error)
  })
}

function runTransaction<T>(
  mode: IDBTransactionMode,
  action: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> {
  return openDb().then(
    (db) =>
      new Promise<T>((resolve, reject) => {
        const transaction = db.transaction(STORE_NAME, mode)
        const request = action(transaction.objectStore(STORE_NAME))
        request.onsuccess = () => resolve(request.result)
        request.onerror = () => reject(request.error)
        transaction.oncomplete = () => db.close()
      }),
  )
}

export async function saveCheckpoint(checkpoint: Checkpoint): Promise<void> {
  await runTransaction('readwrite', (store) =>
    store.put({ ...checkpoint, savedAt: Date.now() }),
  )
}

/** 按文件的指纹找回可续传的 checkpoint。 */
export async function loadCheckpoint(file: FileFingerprint): Promise<Checkpoint | null> {
  const all = await runTransaction<Checkpoint[]>('readonly', (store) => store.getAll())
  const found = (all ?? []).find((entry) => matches(entry, file))
  return found ?? null
}

/** 列出所有 checkpoint，用于在界面上提示「重新选择文件可续传」。 */
export async function listCheckpoints(): Promise<Checkpoint[]> {
  return runTransaction<Checkpoint[]>('readonly', (store) => store.getAll())
}

export async function clearCheckpoint(uploadId: string): Promise<void> {
  await runTransaction('readwrite', (store) => store.delete(uploadId))
}
