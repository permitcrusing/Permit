"""Integration test against a disposable Redis 7+. pip install redis"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import os
import uuid
import redis

db = redis.Redis.from_url(os.getenv("TEST_REDIS_URL", "redis://127.0.0.1:6379/0"), decode_responses=True)
root = Path(__file__).resolve().parents[1]
quota = db.register_script((root / "redis/allowance.lua").read_text())
block = db.register_script((root / "redis/block.lua").read_text())
tag = "{" + uuid.uuid4().hex + "}"
now = db.time()[0]
end = now + 240
caps = [20, 1, end, "r", 70, 10, end, "t"]
counters = [tag + x for x in (":cooldown", ":req", ":tok")]

def step(i, op, *args):
    return quota(keys=[f"{tag}:receipt:{i}", *counters], args=[op, 600, *args])[0]

def reserve(i):
    return step(i, "reserve", *caps)

with ThreadPoolExecutor(20) as pool:
    results = list(pool.map(reserve, range(100)))
assert results.count("held") == 7
assert db.mget(counters[1:]) == ["7", "70"]
i = results.index("held")
assert reserve(i) == "held"
assert step(i,"dispatch") == "sent"
assert step(i,"dispatch") == "duplicate"
assert step(i,"cancel") == "uncertain"
assert step(i,"settle", 3) == step(i,"settle", 3) == "final"
assert db.mget(counters[1:]) == ["7", "63"]
j = results.index("held", i+1)
assert step(j,"cancel") == step(j,"cancel") == "cancelled"
assert db.mget(counters[1:]) == ["6", "53"]
assert block(keys=[counters[0]], args=[end]) == end
assert block(keys=[counters[0]], args=[end-1]) == end
assert reserve(120) == "denied"
print("Redis integration passed")
