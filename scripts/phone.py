"""Reach the paired iPhone for ipa-renew, which embeds this file and runs it with uv.

  phone.py session [--host ip] [--hint ip]

Finds the phone and prints {"udid", "via", "ios"} as one JSON line, or exits 3 if it is out of
reach. It then holds the connection open, which keeps a dozing phone awake while ipa-renew signs,
and reads one JSON line from stdin: the signed .app folders to install. EOF installs nothing.
After each install it prints {"error"}: null, or why that one failed.

usbmuxd comes first: the phone on USB, and on macOS/Windows also a phone Finder or Apple Devices
sees on Wi-Fi. Otherwise the phone is found on the LAN over Bonjour (_apple-mobdev2._tcp) and
reached directly, which is how it works on Linux. Pair records come from wherever the OS keeps them.
A locked iPhone answers only now and then, so the address it was last seen at (--hint) is tried
first, then Bonjour is given a while to hear from it.
"""

import asyncio
import json
import os
import sys
from pathlib import Path

import pymobiledevice3.lockdown as L
from pymobiledevice3.exceptions import (
    ConnectionFailedToUsbmuxdError,
    DeviceNotFoundError,
    NoDeviceConnectedError,
    NotPairedError,
)
from pymobiledevice3.services.installation_proxy import InstallationProxyService

# Over TCP the iOS version is unknown before the session starts, so pymobiledevice3 falls back
# to the pre-iOS-7 ValidatePair request, which modern iOS answers by hanging up.
L.LockdownClient.product_version = property(lambda s: (s.all_values or {}).get("ProductVersion") or "17.0")

NOT_FOUND = (ConnectionFailedToUsbmuxdError, NoDeviceConnectedError, DeviceNotFoundError)
OUT_OF_REACH = 3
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


async def session(host: str | None, hint: str | None) -> int:
    ld = await connect(os.environ.get("IPA_UDID") or None, host, hint)
    if ld is None:
        return OUT_OF_REACH
    async with ld, InstallationProxyService(lockdown=ld) as proxy:
        print(json.dumps({"udid": ld.udid, "via": getattr(ld, "hostname", "usbmux"), "ios": ld.product_version}))
        sys.stdout.flush()
        line = await asyncio.to_thread(sys.stdin.readline)
        for app in json.loads(line) if line.strip() else []:
            error = None
            try:
                await asyncio.wait_for(proxy.install_from_local(Path(app), developer=True), INSTALL_SECONDS)
            except Exception as e:  # the other apps still get their turn
                error = f"{type(e).__name__}: {e}"
            print(json.dumps({"error": error}), flush=True)
    return 0


if __name__ == "__main__":
    args = sys.argv[1:]
    opts = dict(zip(args[1::2], args[2::2]))
    if args[:1] != ["session"] or len(args) % 2 == 0 or not set(opts) <= {"--host", "--hint"}:
        sys.exit(__doc__)
    sys.exit(asyncio.run(session(opts.get("--host"), opts.get("--hint"))))
