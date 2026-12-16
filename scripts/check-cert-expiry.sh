#!/usr/bin/env bash
# 证书到期检查。阿里云免费证书 90 天有效、不能自动续期（#13），
# 所以要在到期前主动提醒，否则整站 HTTPS 会静默失效。
#
# 用法：
#   ./scripts/check-cert-expiry.sh [证书路径]
# 退出码：0 正常 / 1 即将过期 / 2 无法检查
set -euo pipefail

CERT="${1:-./certs/api/fullchain.pem}"
WARN_DAYS="${WARN_DAYS:-30}"

if [ ! -f "$CERT" ]; then
  echo "找不到证书：$CERT" >&2
  exit 2
fi

if ! command -v openssl >/dev/null 2>&1; then
  echo "需要 openssl" >&2
  exit 2
fi

END_RAW="$(openssl x509 -enddate -noout -in "$CERT" | cut -d= -f2)"
if ! END_TS="$(date -d "$END_RAW" +%s 2>/dev/null)"; then
  echo "无法解析到期时间：$END_RAW" >&2
  exit 2
fi

NOW_TS="$(date +%s)"
DAYS=$(( (END_TS - NOW_TS) / 86400 ))

echo "证书：$CERT"
echo "到期：$END_RAW（还有 $DAYS 天）"

if [ "$DAYS" -lt 0 ]; then
  echo "已经过期。立刻重新签发并替换证书。" >&2
  exit 1
fi

if [ "$DAYS" -lt "$WARN_DAYS" ]; then
  echo "警告：$DAYS 天后过期，请去阿里云重新签发（每实名主体每年 20 张）。" >&2
  exit 1
fi

exit 0
