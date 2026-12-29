#!/usr/bin/env python3
"""把 commit-msg 钩子安装到当前仓库的 hooks 目录。"""

from __future__ import annotations

import shutil
import stat
import subprocess
import sys
from pathlib import Path


def main() -> int:
    proc = subprocess.run(
        ["git", "rev-parse", "--git-path", "hooks"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        print("当前目录不是 git 仓库", file=sys.stderr)
        return 1
    hooks_dir = Path(proc.stdout.strip())
    if not hooks_dir.is_absolute():
        hooks_dir = (Path.cwd() / hooks_dir).resolve()
    source = Path(__file__).resolve().parent / "commit-msg"
    target = hooks_dir / "commit-msg"
    hooks_dir.mkdir(parents=True, exist_ok=True)
    if target.exists():
        existing = target.read_text(encoding="utf-8", errors="replace")
        if "tools/git-hooks/check_comments.py" not in existing:
            print(f"已存在其他 commit-msg 钩子，未覆盖：{target}", file=sys.stderr)
            return 1
    shutil.copyfile(source, target)
    try:
        target.chmod(target.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    except OSError:
        pass
    print(f"已安装 commit-msg 钩子：{target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
