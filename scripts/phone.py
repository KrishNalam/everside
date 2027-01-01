"""Reach the paired iPhone for everside, which embeds this file and runs it with uv.

  phone.py session [--host ip] [--hint ip]

Finds the phone and prints {"udid", "via", "ios"} as one JSON line, or exits 3 if it is out of
reach. It then holds the connection open, which keeps a dozing phone awake while everside signs,
and reads one JSON line from stdin: a list of {"app": signed .app folder, "certs": what this printed
when it last installed that same app, or null}. EOF installs nothing. After each app it prints
{"error": null or why it failed, "certs", "quick": whether sending the new profile was enough}.

usbmuxd comes first: the phone on USB, and on macOS/Windows also a phone Finder or Apple Devices
sees on Wi-Fi. Otherwise the phone is found on the LAN over Bonjour (_apple-mobdev2._tcp) and
reached directly, which is how it works on Linux. Pair records come from wherever the OS keeps them.
A locked iPhone answers only now and then, so the address it was last seen at (--hint) is tried
first, then Bonjour is given a while to hear from it.
"""

import asyncio
import hashlib
import io
import json
import os
import plistlib
import sys
from pathlib import Path

import pymobiledevice3.lockdown as L
from pymobiledevice3.exceptions import (
    ConnectionFailedError,
    ConnectionFailedToUsbmuxdError,
    ConnectionTerminatedError,
    DeviceNotFoundError,
    NoDeviceConnectedError,
    NotPairedError,
)
from pymobiledevice3.services.installation_proxy import InstallationProxyService
from pymobiledevice3.services.misagent import MisagentService, ProvisioningProfile

# Over TCP the iOS version is unknown before the session starts, so pymobiledevice3 falls back
# to the pre-iOS-7 ValidatePair request, which modern iOS answers by hanging up.
L.LockdownClient.product_version = property(lambda s: (s.all_values or {}).get("ProductVersion") or "17.0")

NOT_FOUND = (ConnectionFailedToUsbmuxdError, NoDeviceConnectedError, DeviceNotFoundError)
DROPPED = (ConnectionTerminatedError, ConnectionFailedError, OSError, asyncio.IncompleteReadError)
OUT_OF_REACH = 3
ATTEMPTS = 3
BROWSE_SECONDS = 15
INSTALL_SECONDS = 30 * 60  # a phone that leaves mid-install must not hang every later run


async def connect(udid: str | None, host: str | None, hint: str | None) -> L.LockdownClient | None:
    """usbmuxd, then the hinted address, then Bonjour; only `host` if given. None if not found."""
    if host:
        return await L.create_using_mobdev2(hostname=host, udid=udid)
    try:
        return await L.create_using_usbmux(serial=udid)
    except NOT_FOUND:
        pass  # no usbmuxd running, or the phone isn't on it
    if hint:
        try:
            return await L.create_using_mobdev2(hostname=hint, udid=udid)
        except (*NOT_FOUND, NotPairedError):
            pass  # dozing, or the address belongs to something else now
    try:
        return await L.create_using_mobdev2(udid=udid, timeout=BROWSE_SECONDS)
    except NOT_FOUND:
        return None


def team_certs(profile: ProvisioningProfile) -> str:
    """Identifies the signing certificates a profile allows."""
    return hashlib.sha256(b"".join(sorted(profile.plist["DeveloperCertificates"]))).hexdigest()


async def same_app_on_phone(proxy: InstallationProxyService, app: Path) -> bool:
    info = plistlib.loads((app / "Info.plist").read_bytes())
    versions = ["CFBundleVersion", "CFBundleShortVersionString"]
    found = await proxy.lookup({"BundleIDs": [info["CFBundleIdentifier"]], "ReturnAttributes": versions})
    on_phone = (found or {}).get(info["CFBundleIdentifier"])
    return on_phone is not None and all(on_phone.get(v) == info.get(v) for v in versions)


async def send_profiles(ld: L.LockdownClient, profiles: list[ProvisioningProfile]) -> bool:
    """Give the phone new profiles for an app it already has. False if they didn't all stick."""
    async with MisagentService(ld) as misagent:
        for profile in profiles:
            await misagent.install(io.BytesIO(profile.buf))
        there = {p.plist["UUID"] for p in await misagent.copy_all()}
    return all(p.plist["UUID"] in there for p in profiles)


async def renew(ld: L.LockdownClient, app: Path, certs_before: str | None) -> dict:
    """An app stays open-able as long as the phone has a valid profile for its signature. So if the
    phone has the same version, signed with the same certificate, new profiles alone renew it, in
    seconds. Otherwise (or if the phone refuses them) the whole app is installed again."""
    profiles = [ProvisioningProfile(f.read_bytes()) for f in sorted(app.rglob("embedded.mobileprovision"))]
    certs = team_certs(ProvisioningProfile((app / "embedded.mobileprovision").read_bytes()))
    async with InstallationProxyService(lockdown=ld) as proxy:
        if certs == certs_before and await same_app_on_phone(proxy, app):
            try:
                if await send_profiles(ld, profiles):
                    return {"error": None, "certs": certs, "quick": True}
            except DROPPED:
                raise
            except Exception as e:
                print(f"the phone refused the new profile, reinstalling: {e}", file=sys.stderr)
        await proxy.install_from_local(app, developer=True)
    return {"error": None, "certs": certs, "quick": False}


async def session(host: str | None, hint: str | None) -> int:
    ld = await connect(os.environ.get("EVERSIDE_UDID") or None, host, hint)
    if ld is None:
        return OUT_OF_REACH
    udid, address = ld.udid, getattr(ld, "hostname", None)
    print(json.dumps({"udid": udid, "via": address or "usbmux", "ios": ld.product_version}), flush=True)
    line = await asyncio.to_thread(sys.stdin.readline)
    for job in json.loads(line) if line.strip() else []:
        for attempt in range(ATTEMPTS):
            try:
                ld = ld or await connect(udid, host, address)
                if ld is None:
                    raise ConnectionError("lost the phone: it left this Wi-Fi or went to sleep")
                outcome = await asyncio.wait_for(renew(ld, Path(job["app"]), job["certs"]), INSTALL_SECONDS)
                break
            except DROPPED as e:  # reconnect and try again; TimeoutError is an OSError, so it lands here too
                outcome = {"error": f"{type(e).__name__}: {e}"}
                print(f"attempt {attempt + 1}: {outcome['error']}", file=sys.stderr)
                if ld is not None:
                    await close(ld)
                    ld = None
                if isinstance(e, TimeoutError):
                    break
            except Exception as e:  # the other apps still get their turn
                outcome = {"error": f"{type(e).__name__}: {e}"}
                break
        print(json.dumps(outcome), flush=True)
    if ld is not None:
        await close(ld)
    return 0


async def close(ld: L.LockdownClient) -> None:
    try:
        await asyncio.wait_for(ld.close(), 5)
    except Exception:
        pass  # it's gone already


if __name__ == "__main__":
    args = sys.argv[1:]
    opts = dict(zip(args[1::2], args[2::2]))
    if args[:1] != ["session"] or len(args) % 2 == 0 or not set(opts) <= {"--host", "--hint"}:
        sys.exit(__doc__)
    sys.exit(asyncio.run(session(opts.get("--host"), opts.get("--hint"))))
