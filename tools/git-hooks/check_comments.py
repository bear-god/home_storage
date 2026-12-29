#!/usr/bin/env python3
"""commit-msg 钩子：非 docs 提交禁止新增或修改代码文件中的注释（删除允许）。"""

from __future__ import annotations

import ast
import io
import re
import subprocess
import sys
import tokenize
from collections import Counter


CONVENTION_PREFIX = re.compile(
    r"^(?P<type>[A-Za-z][A-Za-z0-9_-]*)(?:\([^)]*\))?!?:\s*"
)
RUST_RAW_PREFIX = re.compile(r"(?:br|cr|r)(?P<hashes>#*)\"")
RUST_IDENT_CHAR = frozenset(
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_"
)
def in_scope(path: str) -> bool:
    normalized = path.replace("\\", "/")
    if normalized.startswith("backend/") and normalized.endswith(".rs"):
        return True
    if normalized.startswith("scripts/") and normalized.endswith(".py"):
        return True
    return False


def run_git(*args: str) -> tuple[int, bytes]:
    proc = subprocess.run(
        ["git", *args],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    return proc.returncode, proc.stdout


def commit_type(message: str) -> str | None:
    for raw in message.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        match = CONVENTION_PREFIX.match(line)
        return match.group("type") if match else None
    return None


def is_merge_commit(message: str, parsed_type: str | None) -> bool:
    if parsed_type == "merge":
        return True
    code, _ = run_git("rev-parse", "-q", "--verify", "MERGE_HEAD")
    if code == 0:
        return True
    first = next(
        (line.strip() for line in message.splitlines() if line.strip() and not line.lstrip().startswith("#")),
        "",
    )
    return first.startswith("Merge ")


def staged_code_changes() -> list[tuple[str, str | None, str]]:
    code, out = run_git("diff", "--cached", "--name-status", "-z", "-M")
    if code != 0:
        return []
    items = out.decode("utf-8", "surrogateescape").split("\0")
    changes: list[tuple[str, str | None, str]] = []
    index = 0
    while index < len(items) and items[index]:
        status = items[index]
        index += 1
        if status.startswith(("R", "C")):
            if index + 1 >= len(items):
                break
            old_path = items[index]
            new_path = items[index + 1]
            index += 2
            if in_scope(new_path):
                changes.append((status[0], old_path, new_path))
        else:
            if index >= len(items):
                break
            path = items[index]
            index += 1
            if status.startswith("D"):
                continue
            if in_scope(path):
                old_path = None if status.startswith("A") else path
                changes.append((status[0], old_path, path))
    return changes


def read_blob(spec: str) -> str:
    code, out = run_git("show", spec)
    if code != 0:
        return ""
    return out.decode("utf-8", "surrogateescape").replace("\r\n", "\n").replace("\r", "\n")


def extract_python_comments(source: str) -> list[str]:
    comments: list[str] = []
    if not source:
        return comments
    try:
        tokens = tokenize.generate_tokens(io.StringIO(source).readline)
        for token in tokens:
            if token.type == tokenize.COMMENT:
                comments.append(token.string.rstrip("\r\n"))
    except (tokenize.TokenError, IndentationError):
        for line in source.splitlines():
            index = line.find("#")
            if index >= 0:
                comments.append(line[index:])
    try:
        tree = ast.parse(source)
    except SyntaxError:
        tree = None
    if tree is not None:
        for node in ast.walk(tree):
            if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
                docstring = ast.get_docstring(node, clean=False)
                if docstring is not None:
                    comments.append(f"DOCSTRING:{docstring}")
    return comments


def extract_rust_comments(source: str) -> list[str]:
    comments: list[str] = []
    index = 0
    length = len(source)
    while index < length:
        char = source[index]
        if char == "/" and index + 1 < length and source[index + 1] == "/":
            end = source.find("\n", index)
            if end < 0:
                end = length
            comments.append(source[index:end])
            index = end + 1
            continue
        if char == "/" and index + 1 < length and source[index + 1] == "*":
            start = index
            index += 2
            depth = 1
            while index < length and depth > 0:
                if source.startswith("/*", index):
                    depth += 1
                    index += 2
                elif source.startswith("*/", index):
                    depth -= 1
                    index += 2
                else:
                    index += 1
            comments.append(source[start:index])
            continue
        if char in "bcr" and (index == 0 or source[index - 1] not in RUST_IDENT_CHAR):
            match = RUST_RAW_PREFIX.match(source, index)
            if match:
                closing = '"' + match.group("hashes")
                end = source.find(closing, match.end())
                index = length if end < 0 else end + len(closing)
                continue
        if char == '"':
            index += 1
            while index < length:
                current = source[index]
                if current == "\\":
                    index += 2
                elif current == '"':
                    index += 1
                    break
                else:
                    index += 1
            continue
        if char == "'":
            if index + 1 < length and source[index + 1] == "\\":
                cursor = index + 2
                while cursor < length:
                    if source[cursor] == "\\":
                        cursor += 2
                        continue
                    if source[cursor] == "'":
                        cursor += 1
                        break
                    cursor += 1
                index = cursor
                continue
            if index + 2 < length and source[index + 2] == "'":
                index += 3
                continue
            index += 1
            continue
        index += 1
    return comments


def extract_comments(path: str, source: str) -> list[str]:
    if path.endswith(".py"):
        return extract_python_comments(source)
    return extract_rust_comments(source)


def preview(text: str, limit: int = 120) -> str:
    single_line = " ".join(text.split())
    if len(single_line) <= limit:
        return single_line
    return single_line[:limit] + "..."


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print("usage: check_comments.py <commit-msg-file>", file=sys.stderr)
        return 1
    message_path = argv[1]
    try:
        with open(message_path, encoding="utf-8", errors="replace") as handle:
            message = handle.read()
    except OSError as error:
        print(f"无法读取提交信息文件: {error}", file=sys.stderr)
        return 1

    parsed_type = commit_type(message)
    if parsed_type == "docs":
        return 0
    if is_merge_commit(message, parsed_type):
        return 0

    violations: list[tuple[str, list[str], list[str]]] = []
    for _status, old_path, new_path in staged_code_changes():
        new_source = read_blob(f":{new_path}")
        old_source = read_blob(f"HEAD:{old_path}") if old_path else ""
        old_comments = extract_comments(old_path or new_path, old_source)
        new_comments = extract_comments(new_path, new_source)
        old_counts = Counter(old_comments)
        new_counts = Counter(new_comments)
        added = list((new_counts - old_counts).elements())
        removed = list((old_counts - new_counts).elements())
        if added:
            violations.append((new_path, added, removed))

    if not violations:
        return 0

    shown_type = parsed_type if parsed_type else "无法解析"
    print(
        f'拒绝提交：commit type 为 "{shown_type}"，不是 docs，'
        "但代码文件中的注释发生了新增或修改。\n",
        file=sys.stderr,
    )
    for path, added, removed in violations:
        print(f"  {path}:", file=sys.stderr)
        for item in added[:5]:
            print(f"    + 新增注释: {preview(item)}", file=sys.stderr)
        if len(added) > 5:
            print(f"    + 另有 {len(added) - 5} 条新增注释", file=sys.stderr)
        for item in removed[:5]:
            print(f"    - 被替换的旧注释: {preview(item)}", file=sys.stderr)
        if len(removed) > 5:
            print(f"    - 另有 {len(removed) - 5} 条被替换的旧注释", file=sys.stderr)
    print(
        "\n请把注释与文档变更放入独立的 docs 提交："
        "在代码提交中撤回注释的新增或修改，再用 type 为 docs 的提交处理注释和文档。",
        file=sys.stderr,
    )
    return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
