/**
 * 极简 EXIF 拍摄时间读取。
 *
 * 只做一件事：从 JPEG 的 APP1 Exif 段里读 `DateTimeOriginal`（退而求其次
 * `DateTimeDigitized` / `DateTime`）。不依赖第三方库，也不解析方向、GPS 等字段——
 * 浏览器生成缩略图时用 `createImageBitmap({ imageOrientation: 'from-image' })`
 * 自己处理方向。
 *
 * 任何解析失败都返回 `null`：拍摄时间只是排序提示，不值得为它阻断上传。
 */

/** 只读文件开头这一段，足够覆盖绝大多数相机的 APP1 段。 */
export const EXIF_PROBE_BYTES = 128 * 1024

/** 1990-01-01，与后端 `media::TAKEN_AT_FLOOR_MS` 一致。 */
const TAKEN_AT_FLOOR_MS = 631_152_000_000

function readU16(bytes: Uint8Array, offset: number, little: boolean): number {
  return little
    ? bytes[offset] | (bytes[offset + 1] << 8)
    : (bytes[offset] << 8) | bytes[offset + 1]
}

function readU32(bytes: Uint8Array, offset: number, little: boolean): number {
  if (little) {
    return (
      (bytes[offset] |
        (bytes[offset + 1] << 8) |
        (bytes[offset + 2] << 16) |
        (bytes[offset + 3] << 24)) >>>
      0
    )
  }
  return (
    ((bytes[offset] << 24) |
      (bytes[offset + 1] << 16) |
      (bytes[offset + 2] << 8) |
      bytes[offset + 3]) >>>
    0
  )
}

/** 解析 `YYYY:MM:DD HH:MM:SS`，按本地时间解释（相机记录的就是当地时间）。 */
export function parseExifDateString(raw: string): number | null {
  const match = /^(\d{4}):(\d{2}):(\d{2})[ T](\d{2}):(\d{2}):(\d{2})/.exec(
    raw.trim(),
  )
  if (!match) return null
  const year = Number(match[1])
  const month = Number(match[2])
  const day = Number(match[3])
  const hour = Number(match[4])
  const minute = Number(match[5])
  const second = Number(match[6])
  if (
    year < 1990 ||
    month < 1 ||
    month > 12 ||
    day < 1 ||
    day > 31 ||
    hour > 23 ||
    minute > 59 ||
    second > 59
  ) {
    return null
  }
  const date = new Date(year, month - 1, day, hour, minute, second)
  if (
    date.getFullYear() !== year ||
    date.getMonth() !== month - 1 ||
    date.getDate() !== day
  ) {
    return null
  }
  const ms = date.getTime()
  return Number.isFinite(ms) && ms >= TAKEN_AT_FLOOR_MS ? ms : null
}

function parseTiffDateTime(
  bytes: Uint8Array,
  tiffStart: number,
  segmentEnd: number,
): number | null {
  if (tiffStart + 8 > segmentEnd) return null
  const order = String.fromCharCode(bytes[tiffStart], bytes[tiffStart + 1])
  const little = order === 'II'
  if (!little && order !== 'MM') return null
  if (readU16(bytes, tiffStart + 2, little) !== 42) return null

  const values = new Map<number, string>()

  function readIfd(ifdOffset: number, depth: number): void {
    if (ifdOffset < tiffStart || ifdOffset + 2 > segmentEnd) return
    const count = readU16(bytes, ifdOffset, little)
    const entriesStart = ifdOffset + 2
    if (entriesStart + count * 12 > segmentEnd) return

    for (let index = 0; index < count; index += 1) {
      const entry = entriesStart + index * 12
      const tag = readU16(bytes, entry, little)
      const type = readU16(bytes, entry + 2, little)
      const componentCount = readU32(bytes, entry + 4, little)

      // Exif IFD 指针（0x8769）/ GPS 等其他子 IFD 不关心。只需要进 Exif IFD。
      if (tag === 0x8769 && depth === 0) {
        const pointer = readU32(bytes, entry + 8, little)
        readIfd(tiffStart + pointer, depth + 1)
        continue
      }

      // DateTimeOriginal / DateTimeDigitized / DateTime 都是 ASCII。
      if (tag === 0x9003 || tag === 0x9004 || tag === 0x0132) {
        if (type !== 2 || componentCount < 1 || componentCount > 32) continue
        let valueOffset = entry + 8
        if (componentCount > 4) {
          valueOffset = tiffStart + readU32(bytes, entry + 8, little)
        }
        if (valueOffset < tiffStart || valueOffset + componentCount > segmentEnd) {
          continue
        }
        let raw = ''
        for (let i = 0; i < componentCount; i += 1) {
          const byte = bytes[valueOffset + i]
          if (byte === 0) break
          raw += String.fromCharCode(byte)
        }
        values.set(tag, raw)
      }
    }
  }

  readIfd(tiffStart + readU32(bytes, tiffStart + 4, little), 0)
  const raw = values.get(0x9003) ?? values.get(0x9004) ?? values.get(0x0132)
  return raw ? parseExifDateString(raw) : null
}

/** 从可能是 JPEG 的字节流里解析拍摄时间。不是 JPEG 或解析失败返回 null。 */
export function parseExifDateTime(input: ArrayBuffer | Uint8Array): number | null {
  const bytes = input instanceof Uint8Array ? input : new Uint8Array(input)
  if (bytes.length < 4 || bytes[0] !== 0xff || bytes[1] !== 0xd8) return null

  let offset = 2
  while (offset + 4 <= bytes.length) {
    // 跳过填充的 0xFF。
    while (offset < bytes.length && bytes[offset] === 0xff) offset += 1
    if (offset >= bytes.length) break
    const marker = bytes[offset]
    offset += 1

    // SOI/EOI/SOS 或独立标记：没有长度字段。
    if (marker === 0xda || marker === 0xd9) break
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd7)) continue

    if (offset + 2 > bytes.length) break
    const length = (bytes[offset] << 8) | bytes[offset + 1]
    if (length < 2) break
    const segmentStart = offset + 2
    const segmentEnd = offset + length
    if (segmentEnd > bytes.length) break

    if (
      marker === 0xe1 &&
      segmentEnd - segmentStart >= 6 &&
      bytes[segmentStart] === 0x45 && // E
      bytes[segmentStart + 1] === 0x78 && // x
      bytes[segmentStart + 2] === 0x69 && // i
      bytes[segmentStart + 3] === 0x66 && // f
      bytes[segmentStart + 4] === 0x00 &&
      bytes[segmentStart + 5] === 0x00
    ) {
      return parseTiffDateTime(bytes, segmentStart + 6, segmentEnd)
    }

    offset = segmentEnd
  }
  return null
}

/** 读取文件开头的 EXIF 拍摄时间；任何失败都返回 null。 */
export async function readExifTakenAt(file: Blob): Promise<number | null> {
  try {
    const buffer = await file.slice(0, EXIF_PROBE_BYTES).arrayBuffer()
    return parseExifDateTime(buffer)
  } catch {
    return null
  }
}
