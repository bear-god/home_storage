/**
 * `ali-oss` 的最小类型声明。
 *
 * 这个包不随附类型（最后发布于 2025-05，已被维护者放下），而我们只用
 * `multipartUpload` 与 `cancel` 两个方法，所以真正的接口定义写在
 * `uploads/uploader.ts` 的 `AliOssClient` 里，这里只负责让模块可解析。
 */
declare module 'ali-oss' {
  const OSS: unknown
  export default OSS
}
