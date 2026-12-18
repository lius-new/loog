"""A file-backed JSON repository with expiration and atomic replacement."""

from __future__ import annotations

import hashlib
import json
import os
import tempfile
from contextlib import contextmanager
from dataclasses import asdict, dataclass
from datetime import datetime, timezone
from pathlib import Path
from threading import RLock
from typing import Iterator, Generic, Mapping, TypeVar

T = TypeVar("T")
Key = tuple[str, str]


@dataclass(frozen=True)
class Entry(Generic[T]):
    value: T
    expires: float

    @property
    def fresh(self) -> bool:
        return self.expires > datetime.now(timezone.utc).timestamp()


class Repository:
    def __init__(self, directory: Path) -> None:
        self.directory = directory
        self.directory.mkdir(parents=True, exist_ok=True)
        self._lock = RLock()
        self._snapshot: dict[Key, Entry[object]] = {}

    def _path(self, key: Key) -> Path:
        identity = hashlib.sha256("\x00".join(key).encode()).hexdigest()
        return self.directory / f"{identity}.json"

    @contextmanager
    def transaction(self) -> Iterator[dict[Key, Entry[object]]]:
        with self._lock:
            draft = self._snapshot.copy()
            try:
                yield draft
            except Exception:
                raise
            else:
                self._snapshot = draft

    def put(self, key: Key, value: object, *, ttl: float = 120) -> None:
        entry = Entry(value, datetime.now(timezone.utc).timestamp() + ttl)
        target = self._path(key)
        with self.transaction() as snapshot:
            fd, name = tempfile.mkstemp(dir=self.directory, prefix="pending-")
            try:
                with os.fdopen(fd, "w", encoding="utf-8") as stream:
                    json.dump(asdict(entry), stream, ensure_ascii=False)
                    stream.flush()
                    os.fsync(stream.fileno())
                os.replace(name, target)
            finally:
                Path(name).unlink(missing_ok=True)
            snapshot[key] = entry

    def get(self, key: Key) -> object | None:
        with self._lock:
            entry = self._snapshot.get(key)
            if entry is None:
                try:
                    raw = json.loads(self._path(key).read_text(encoding="utf-8"))
                    entry = Entry(raw["value"], float(raw["expires"]))
                except (OSError, ValueError, KeyError, TypeError):
                    return None
                self._snapshot[key] = entry
            if entry.fresh:
                return entry.value
            self._snapshot.pop(key, None)
            return None


def normalize_settings(config: Mapping[str, object]) -> dict[str, object]:
    defaults: dict[str, object] = {"locale": "zh-CN", "rows": 25, "compact": False}
    for key, value in config.items():
        match key, value:
            case "rows", int(count) if 1 <= count <= 200:
                defaults[key] = count
            case "locale", str(locale) if locale:
                defaults[key] = locale
            case "compact", bool(flag):
                defaults[key] = flag
    return defaults


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        repo = Repository(Path(directory))
        cache_key = ("dashboard", "tenant-demo")
        repo.put(cache_key, normalize_settings({"rows": 40, "compact": True}))
        print(repo.get(cache_key))
