import { describe, expect, it } from 'vitest'
import {
  parseExifDateTime,
  parseExifDateString,
  readExifTakenAt,
} from './exif'

function put16(
  target: Uint8Array,
  offset: number,
  value: number,
  little: boolean,
): void {
  if (little) {
    target[offset] = value & 0xff
    target[offset + 1] = (value >>> 8) & 0xff
  } else {
    target[offset] = (value >>> 8) & 0xff
    target[offset + 1] = value & 0xff
  }
}

function put32(
  target: Uint8Array,
  offset: number,
  value: number,
  little: boolean,
): void {
  if (little) {
    target[offset] = value & 0xff
    target[offset + 1] = (value >>> 8) & 0xff
    target[offset + 2] = (value >>> 16) & 0xff
    target[offset + 3] = (value >>> 24) & 0xff
  } else {
    target[offset] = (value >>> 24) & 0xff
    target[offset + 1] = (value >>> 16) & 0xff
    target[offset + 2] = (value >>> 8) & 0xff
    target[offset + 3] = value & 0xff
  }
}

/** 造一个最小 TIFF：DateTime 在 IFD0，或 DateTimeOriginal 在 Exif IFD。 */
function buildExifTiff(
  little: boolean,
  dateString: string,
  useExifIfd: boolean,
): Uint8Array {
  const date = new TextEncoder().encode(`${dateString}\0`)

  if (!useExifIfd) {
    const bytes = new Uint8Array(26 + date.length)
    bytes[0] = little ? 0x49 : 0x4d
    bytes[1] = little ? 0x49 : 0x4d
    put16(bytes, 2, 42, little)
    put32(bytes, 4, 8, little)
    put16(bytes, 8, 1, little)
    put16(bytes, 10, 0x0132, little) // DateTime
    put16(bytes, 12, 2, little) // ASCII
    put32(bytes, 14, date.length, little)
    put32(bytes, 18, 26, little)
    put32(bytes, 22, 0, little)
    bytes.set(date, 26)
    return bytes
  }

  const bytes = new Uint8Array(44 + date.length)
  bytes[0] = little ? 0x49 : 0x4d
  bytes[1] = little ? 0x49 : 0x4d
  put16(bytes, 2, 42, little)
  put32(bytes, 4, 8, little)

  // IFD0 指向 Exif IFD（偏移 26）
  put16(bytes, 8, 1, little)
  put16(bytes, 10, 0x8769, little)
  put16(bytes, 12, 4, little)
  put32(bytes, 14, 1, little)
  put32(bytes, 18, 26, little)
  put32(bytes, 22, 0, little)

  // Exif IFD：DateTimeOriginal
  put16(bytes, 26, 1, little)
  put16(bytes, 28, 0x9003, little)
  put16(bytes, 30, 2, little)
  put32(bytes, 32, date.length, little)
  put32(bytes, 36, 44, little)
  put32(bytes, 40, 0, little)
  bytes.set(date, 44)
  return bytes
}

function wrapJpeg(tiff: Uint8Array): Uint8Array {
  const exifHeader = new TextEncoder().encode('Exif\0\0')
  const length = 2 + exifHeader.length + tiff.length
  const out = new Uint8Array(2 + 2 + 2 + exifHeader.length + tiff.length + 2)
  out[0] = 0xff
  out[1] = 0xd8
  out[2] = 0xff
  out[3] = 0xe1
  out[4] = (length >>> 8) & 0xff
  out[5] = length & 0xff
  out.set(exifHeader, 6)
  out.set(tiff, 12)
  out[out.length - 2] = 0xff
  out[out.length - 1] = 0xd9
  return out
}

const DATE_STRING = '2026:12:07 14:05:00'
const EXPECTED = new Date(2026, 11, 7, 14, 5, 0).getTime()

describe('parseExifDateTime', () => {
  it('读取小端（II）IFD0 里的 DateTime', () => {
    const jpeg = wrapJpeg(buildExifTiff(true, DATE_STRING, false))
    expect(parseExifDateTime(jpeg)).toBe(EXPECTED)
  })

  it('读取大端（MM）Exif IFD 里的 DateTimeOriginal', () => {
    const jpeg = wrapJpeg(buildExifTiff(false, DATE_STRING, true))
    expect(parseExifDateTime(jpeg)).toBe(EXPECTED)
  })

  it('不是 JPEG 或没有 EXIF 时返回 null', () => {
    expect(parseExifDateTime(new Uint8Array([]))).toBeNull()
    expect(parseExifDateTime(new TextEncoder().encode('not a jpeg'))).toBeNull()
    expect(parseExifDateTime(new Uint8Array([0xff, 0xd8, 0xff, 0xd9]))).toBeNull()
  })

  it('APP1 段被截断时安全返回 null', () => {
    const jpeg = wrapJpeg(buildExifTiff(true, DATE_STRING, false))
    const truncated = jpeg.slice(0, 20)
    expect(parseExifDateTime(truncated)).toBeNull()
  })
})

describe('parseExifDateString', () => {
  it('解析合法本地时间', () => {
    expect(parseExifDateString('2026:12:07 14:05:00')).toBe(EXPECTED)
  })

  it('拒绝不存在的日期、过早年份与乱码', () => {
    expect(parseExifDateString('2026:02:30 14:05:00')).toBeNull()
    expect(parseExifDateString('1989:12:31 23:59:59')).toBeNull()
    expect(parseExifDateString('2026-12-07 14:05:00')).toBeNull()
    expect(parseExifDateString('hello')).toBeNull()
  })
})

describe('readExifTakenAt', () => {
  it('从 Blob 开头读取拍摄时间', async () => {
    const jpeg = wrapJpeg(buildExifTiff(true, DATE_STRING, false))
    const blob = new Blob([new Uint8Array(jpeg)])
    expect(await readExifTakenAt(blob)).toBe(EXPECTED)
  })

  it('读取失败时返回 null', async () => {
    const broken = {
      slice: () => {
        throw new Error('boom')
      },
    } as unknown as Blob
    await expect(readExifTakenAt(broken)).resolves.toBeNull()
  })
})
