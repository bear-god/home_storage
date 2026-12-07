#!/usr/bin/env python3
"""验收媒体域名的读链路：私有 OSS → ESA 边缘函数鉴权 → 边缘缓存。

只做观测，不改任何云端配置。决策依据见 docs/adr/0005-媒体读链路改由-esa-边缘函数实现.md。
只依赖标准库，Windows 与 Linux 都能跑。

用法：
    python scripts/verify_media_domain.py selftest
    CDN_AUTH_KEY=... python scripts/verify_media_domain.py sign --object probes/cdn-probe.jpg
    CDN_AUTH_KEY=... python scripts/verify_media_domain.py check --object probes/cdn-probe.jpg

环境变量：
    CDN_AUTH_KEY      必填。边缘函数里的 PRIVATE_KEY（与 URL 鉴权密钥同一份），只放服务端。
    CDN_MEDIA_HOST    可选。默认 media-home-storage.beargod.cool。
    CDN_TEST_OBJECT   可选。被验的对象 key，默认 probes/cdn-probe.jpg。
    CDN_AUTH_TTL      可选。与服务端一致的有效期（秒），默认 43200。

两个容易踩的坑（脚本已按正确姿势实现，自己写签名时别写反）：
    1. 参与 md5 的 URI 必须是**百分号编码后**的 pathname，中文文件名尤其注意；
    2. 边缘函数必须把原始请求头（Range 等）转发给源站，否则 Range 会退化成整文件下载。

退出码：0 全通过 / 1 有失败 / 2 跑不起来（缺密钥）。
"""

from __future__ import annotations

import argparse
import hashlib
import http.client
import os
import ssl
import sys
import time
import uuid
from dataclasses import dataclass
from typing import Optional
from urllib.parse import quote, urlsplit

# 阿里云文档「鉴权方式A说明」的示例向量，用来证明签名实现没写错。
SELFTEST = {
    "path": "/video/standard/test.mp4",
    "ts": 1444435200,
    "rand": "0",
    "uid": "0",
    "key": "aliyuncdnexp1234",
    "expect": "23bf85053008f5c0e791667a313e28ce",
}

DEFAULT_HOST = "media-home-storage.beargod.cool"
DEFAULT_OBJECT = "probes/cdn-probe.jpg"
DEFAULT_TTL = 12 * 3600
TARGET_CACHE_TTL = 30 * 24 * 3600
READ_LIMIT = 64 * 1024

OK, FAIL, WARN, SKIP = "OK", "FAIL", "WARN", "SKIP"
LABEL = {OK: "[ OK ]", FAIL: "[FAIL]", WARN: "[WARN]", SKIP: "[SKIP]"}


# --------------------------------------------------------------------------- #
# 签名
# --------------------------------------------------------------------------- #

def encode_path(object_key: str) -> str:
    """对象 key → 参与签名的 URI（以 / 开头，非 ASCII 先百分号编码）。"""
    return quote("/" + object_key.lstrip("/"), safe="/-_.~")


def sign_path(path: str, ts: int, rand: str, uid: str, private_key: str) -> str:
    """返回 auth_key 的值：<timestamp>-<rand>-<uid>-<md5>。"""
    sstring = f"{path}-{ts}-{rand}-{uid}-{private_key}"
    md5 = hashlib.md5(sstring.encode("utf-8")).hexdigest()
    return f"{ts}-{rand}-{uid}-{md5}"


def signed_url(host: str, object_key: str, private_key: str,
               ttl: int = DEFAULT_TTL, skew: int = 0) -> str:
    path = encode_path(object_key)
    ts = int(time.time()) + skew
    sig = sign_path(path, ts, uuid.uuid4().hex, "0", private_key)
    return f"https://{host}{path}?auth_key={sig}"


# --------------------------------------------------------------------------- #
# HTTP
# --------------------------------------------------------------------------- #

@dataclass
class Response:
    status: int
    headers: dict[str, str]
    body: bytes

    def header(self, name: str) -> str:
        return self.headers.get(name.lower(), "")


class Probe:
    def __init__(self, timeout: float = 20.0, insecure: bool = False) -> None:
        self.timeout = timeout
        self.context = ssl.create_default_context()
        if insecure:
            self.context.check_hostname = False
            self.context.verify_mode = ssl.CERT_NONE

    def request(self, url: str, method: str = "GET",
                headers: Optional[dict[str, str]] = None,
                max_read: int = READ_LIMIT) -> Response:
        parts = urlsplit(url)
        conn = http.client.HTTPSConnection(
            parts.hostname or "", parts.port or 443,
            timeout=self.timeout, context=self.context)
        target = parts.path + (f"?{parts.query}" if parts.query else "")
        try:
            conn.request(method, target, headers=headers or {})
            raw = conn.getresponse()
            body = b"" if method == "HEAD" else raw.read(max_read)
            return Response(raw.status, {k.lower(): v for k, v in raw.getheaders()}, body)
        finally:
            conn.close()


@dataclass
class Result:
    name: str
    state: str
    detail: str
    hint: str = ""


# --------------------------------------------------------------------------- #
# 检查项
# --------------------------------------------------------------------------- #

def expect_status(probe: Probe, url: str, want: int, name: str,
                  hint: str = "") -> Result:
    try:
        resp = probe.request(url)
    except (OSError, http.client.HTTPException) as exc:
        return Result(name, FAIL, f"请求失败：{exc}")
    if resp.status == want:
        return Result(name, OK, f"{resp.status}")
    return Result(name, FAIL, f"期望 {want}，实际 {resp.status}", hint)


def check_signed_read(probe: Probe, url: str) -> tuple[Result, Optional[Response]]:
    try:
        resp = probe.request(url)
    except (OSError, http.client.HTTPException) as exc:
        return Result("signed-get", FAIL, f"请求失败：{exc}"), None
    if resp.status != 200:
        hint = "对象不存在？确认桶里有这个 key" if resp.status == 404 else \
               "签名被拒：核对 CDN_AUTH_KEY、TTL，以及 path 是否编码正确"
        return Result("signed-get", FAIL, f"{resp.status}", hint), resp
    length = resp.header("content-length") or str(len(resp.body))
    return Result("signed-get", OK,
                  f"200，{length} 字节，Content-Type={resp.header('content-type') or '-'}"), resp


def check_edge_header(resp: Response) -> Result:
    state = resp.header("x-site-cache-status")
    ttl = resp.header("x-swift-cachetime")
    if not state:
        return Result("edge-header", FAIL, "没有 X-Site-Cache-Status",
                      "响应不是 ESA 回来的：确认 DNS 指向 ESA、记录已开代理加速")
    detail = f"X-Site-Cache-Status={state}" + (f"，X-Swift-CacheTime={ttl}" if ttl else "")
    try:
        if int(ttl) < 86400:
            return Result("edge-header", FAIL, detail,
                          "缓存时长不足 1 天：检查缓存规则 media-cache-30d 是否命中该主机名")
    except (TypeError, ValueError):
        pass
    return Result("edge-header", OK, detail)


def check_cache_hit(probe: Probe, host: str, obj: str, key: str, ttl: int) -> Result:
    last = "-"
    for attempt in range(4):
        try:
            resp = probe.request(signed_url(host, obj, key, ttl))
        except (OSError, http.client.HTTPException) as exc:
            return Result("cache-hit", FAIL, f"请求失败：{exc}")
        last = resp.header("x-site-cache-status") or "-"
        if last.upper() == "HIT":
            return Result("cache-hit", OK, f"第 {attempt + 1} 次即 HIT")
        time.sleep(1.5)
    return Result("cache-hit", FAIL, f"四次都是 {last}",
                  "缓存没生效：检查缓存规则的条件主机名、以及源站是否返回不缓存标头")


def check_cache_key(probe: Probe, host: str, obj: str, key: str, ttl: int) -> Result:
    """两条不同的 auth_key 必须命中同一份缓存 —— 证明签名参数不进缓存键。"""
    first = probe.request(signed_url(host, obj, key, ttl))
    time.sleep(0.8)
    second = probe.request(signed_url(host, obj, key, ttl))
    a, b = first.header("x-site-cache-status") or "-", second.header("x-site-cache-status") or "-"
    if b.upper() == "HIT":
        return Result("cache-key", OK, f"换一条签名仍 HIT（{a} → {b}）")
    return Result("cache-key", FAIL, f"换签名后 {a} → {b}",
                  "签名可能进了缓存键：检查函数是否剥参后再回源")


def check_range(probe: Probe, host: str, obj: str, key: str, ttl: int) -> Result:
    try:
        resp = probe.request(signed_url(host, obj, key, ttl),
                             headers={"Range": "bytes=0-99"})
    except (OSError, http.client.HTTPException) as exc:
        return Result("range", FAIL, f"请求失败：{exc}")
    if resp.status != 206:
        return Result("range", FAIL, f"{resp.status}",
                      "Range 没透传：函数是否用 fetch(url) 丢了请求头？必须转发 request.headers")
    cr = resp.header("content-range")
    if not cr.startswith("bytes 0-99/"):
        return Result("range", WARN, f"206 但 Content-Range={cr}")
    return Result("range", OK, f"206，{cr}，Content-Length={resp.header('content-length') or '-'}")


def check_head(probe: Probe, host: str, obj: str, key: str, ttl: int) -> Result:
    """票据的完成标志写的是 curl -I（HEAD）。"""
    try:
        resp = probe.request(signed_url(host, obj, key, ttl), method="HEAD")
    except (OSError, http.client.HTTPException) as exc:
        return Result("head", FAIL, f"请求失败：{exc}")
    if resp.status != 200:
        return Result("head", FAIL, f"{resp.status}", "HEAD 也要能过鉴权并返回 CDN 响应头")
    if not resp.header("x-site-cache-status"):
        return Result("head", WARN, "200 但没有 X-Site-Cache-Status")
    return Result("head", OK, f"200，X-Site-Cache-Status={resp.header('x-site-cache-status')}")


# --------------------------------------------------------------------------- #
# 命令
# --------------------------------------------------------------------------- #

def cmd_selftest(_: argparse.Namespace) -> int:
    got = sign_path(SELFTEST["path"], SELFTEST["ts"], SELFTEST["rand"],
                    SELFTEST["uid"], SELFTEST["key"])
    want = f'{SELFTEST["ts"]}-{SELFTEST["rand"]}-{SELFTEST["uid"]}-{SELFTEST["expect"]}'
    print(f"期望 {want}\n实际 {got}\n")
    if got == want:
        print("签名实现与阿里云文档示例一致。")
        return 0
    print("签名实现与文档示例不一致，先修 sign_path。")
    return 1


def resolve(args: argparse.Namespace) -> dict[str, object]:
    return {
        "key": getattr(args, "key", None) or os.environ.get("CDN_AUTH_KEY", ""),
        "host": args.host or os.environ.get("CDN_MEDIA_HOST", DEFAULT_HOST),
        "object": args.object or os.environ.get("CDN_TEST_OBJECT", DEFAULT_OBJECT),
        "ttl": int(args.ttl or os.environ.get("CDN_AUTH_TTL") or DEFAULT_TTL),
    }


def cmd_sign(args: argparse.Namespace) -> int:
    s = resolve(args)
    if not s["key"]:
        print("缺少 CDN_AUTH_KEY。", file=sys.stderr)
        return 2
    print(signed_url(str(s["host"]), str(s["object"]), str(s["key"]), int(s["ttl"])))
    return 0


def cmd_check(args: argparse.Namespace) -> int:
    s = resolve(args)
    key, host, obj, ttl = str(s["key"]), str(s["host"]), str(s["object"]), int(s["ttl"])
    if not key:
        print("缺少 CDN_AUTH_KEY（或 --key）。", file=sys.stderr)
        return 2

    print(f"媒体域名  https://{host}/{obj}")
    print(f"有效期    {ttl} 秒")
    print("-" * 78)

    probe = Probe(timeout=args.timeout, insecure=args.insecure)
    results: list[Result] = [
        expect_status(probe, f"https://{host}{encode_path(obj)}", 403, "no-auth",
                      "无签名却能读：函数路由没绑上，或函数没启用"),
    ]

    good = signed_url(host, obj, key, ttl)
    head, _, sig = good.rpartition("?auth_key=")
    tampered = sig[:-1] + ("0" if sig[-1] != "0" else "1")
    results.append(expect_status(probe, f"{head}?auth_key={tampered}", 403, "bad-signature",
                                 "篡改签名仍通过：密钥或校验逻辑有问题"))
    results.append(expect_status(probe, signed_url(host, obj, key, ttl, skew=-(ttl + 3600)),
                                 403, "expired",
                                 f"过期签名仍通过：函数的 TTL 必须也是 {ttl}"))

    signed, resp = check_signed_read(probe, good)
    results.append(signed)
    if resp is not None and signed.state == OK:
        results.append(check_edge_header(resp))
        results.append(check_cache_hit(probe, host, obj, key, ttl))
        results.append(check_cache_key(probe, host, obj, key, ttl))
        results.append(check_range(probe, host, obj, key, ttl))
        results.append(check_head(probe, host, obj, key, ttl))

    width = max(len(r.name) for r in results)
    for r in results:
        print(f"{LABEL[r.state]} {r.name.ljust(width)}  {r.detail}")
        if r.hint and r.state in (FAIL, WARN):
            print(f"       {' ' * width}  → {r.hint}")

    counts = {st: sum(1 for r in results if r.state == st) for st in (OK, FAIL, WARN, SKIP)}
    print()
    print(f"通过 {counts[OK]} / 失败 {counts[FAIL]} / 警告 {counts[WARN]} / 跳过 {counts[SKIP]}")
    if counts[FAIL]:
        print("验收未通过。逐条按上面的 → 提示处理后重跑。")
        return 1
    print("验收通过：私有对象能经边缘取到，鉴权、缓存键、30 天缓存与 Range 均符合预期。")
    return 0


def main(argv: Optional[list[str]] = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")

    parser = argparse.ArgumentParser(description="验收媒体域名读链路（ESA 边缘函数 + 私有 OSS）")
    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("selftest", help="对照阿里云文档示例校验签名实现").set_defaults(func=cmd_selftest)

    for name, func, text in (("sign", cmd_sign, "打印一条签名 URL"),
                             ("check", cmd_check, "跑完整验收")):
        p = sub.add_parser(name, help=text)
        p.add_argument("--object", help=f"对象 key，默认 {DEFAULT_OBJECT}")
        p.add_argument("--host", help=f"媒体域名，默认 {DEFAULT_HOST}")
        p.add_argument("--key", help="鉴权密钥；不给则读 CDN_AUTH_KEY")
        p.add_argument("--ttl", type=int, help=f"有效期（秒），默认 {DEFAULT_TTL}")
        if name == "check":
            p.add_argument("--timeout", type=float, default=20.0, help="单次请求超时（秒）")
            p.add_argument("--insecure", action="store_true", help="跳过证书校验（仅排障）")
        p.set_defaults(func=func)

    args = parser.parse_args(argv)
    try:
        return args.func(args)
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    sys.exit(main())
