"""Runs scripts/phone.py against a fake phone: retries, refusals, and when a new profile is enough.

uv run --no-project --python 3.13 --with pymobiledevice3==11.82.0 python -I tests/phone_check.py scripts/phone.py
"""

import asyncio, importlib.util, io, json, plistlib, sys, tempfile
from pathlib import Path
from pymobiledevice3.exceptions import ConnectionTerminatedError

sp = importlib.util.spec_from_file_location("phone", sys.argv[1])
p = importlib.util.module_from_spec(sp)
sp.loader.exec_module(p)
d = Path(tempfile.mkdtemp())
log = []
drops = {"drop": 1, "gone": 9}
refuse = set()


def app(n, cert=b"C"):
    a = d / n
    a.mkdir(exist_ok=True)
    (a / "Info.plist").write_bytes(
        plistlib.dumps({"CFBundleIdentifier": n, "CFBundleVersion": "1", "CFBundleShortVersionString": "1"})
    )
    (a / "embedded.mobileprovision").write_bytes(b"sig" + plistlib.dumps({"UUID": n, "DeveloperCertificates": [cert]}))
    return str(a)


class LD:
    udid = "U"
    product_version = "27"

    async def close(s):
        log.append("close")


class Proxy:
    def __init__(s, lockdown):
        pass

    async def __aenter__(s):
        return s

    async def __aexit__(s, *a):
        pass

    async def lookup(s, o):
        i = o["BundleIDs"][0]
        return (
            {}
            if i == "deleted"
            else {i: {"CFBundleVersion": "2" if i == "newer" else "1", "CFBundleShortVersionString": "1"}}
        )

    async def install_from_local(s, path, developer):
        n = path.name
        log.append("install " + n)
        if drops.get(n, 0) > 0:
            drops[n] -= 1
            raise ConnectionTerminatedError()
        if n == "bad":
            raise ValueError("nope")
        if n == "hang":
            await asyncio.sleep(99)


class Mis:
    got = []

    def __init__(s, ld):
        pass

    async def __aenter__(s):
        return s

    async def __aexit__(s, *a):
        pass

    async def install(s, f):
        b = p.ProvisioningProfile(f.read())
        if b.plist["UUID"] == "refused":
            raise ValueError("no")
        s.got.append(b)

    async def copy_all(s):
        return s.got


async def c(*a):
    return LD()


p.connect = c
p.InstallationProxyService = Proxy
p.MisagentService = Mis
p.INSTALL_SECONDS = 0.3
C = p.team_certs(p.ProvisioningProfile((Path(app("x")) / "embedded.mobileprovision").read_bytes()))


def run(jobs):
    o = sys.stdout
    sys.stdout = io.StringIO()
    sys.stdin = io.StringIO(json.dumps(jobs) + "\n")
    try:
        rc = asyncio.run(p.session(None, None))
        out = sys.stdout.getvalue()
    finally:
        sys.stdout = o
    return rc, [json.loads(l) for l in out.splitlines()][1:]


names = ["ok", "same", "deleted", "newer", "refused", "drop", "gone", "bad", "hang", "last"]
rc, r = run(
    [{"app": app(n), "certs": C if n in ("same", "deleted", "newer", "refused") else None} for n in names]
    + [{"app": app("othercert", b"D"), "certs": C}]
)
res = dict(zip(names + ["othercert"], r))
assert rc == 0 and len(r) == 11
for n in ("ok", "deleted", "newer", "refused", "drop", "last", "othercert"):
    assert res[n]["error"] is None and res[n]["quick"] is False, (n, res[n])
assert res["same"]["quick"] is True and "install same" not in log
assert (
    log.count("install drop") == 2
    and log.count("install gone") == 3
    and res["gone"]["error"]
    and "nope" in res["bad"]["error"]
)
assert log.count("install hang") == 1 and "Timeout" in res["hang"]["error"]
print("all phone.py cases ok")
