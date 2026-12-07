/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** 生产环境的 API 源，例如 https://hs-api.beargod.cool 。留空表示同源（本地由 Vite 代理）。 */
  readonly VITE_API_BASE?: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}
