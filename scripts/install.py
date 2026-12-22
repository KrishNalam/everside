"""Install already-signed .app folders on the phone. Usage: install.py <udid> <usb|IP> <app>...

Used instead of idevice for the install step: idevice's AFC connection over Wi-Fi gets
dropped by iOS 27 right after the TLS handshake, while pymobiledevice3's works.
"""
import asyncio
import plistlib
import sys
from pathlib import Path

import pymobiledevice3.lockdown as L
from pymobiledevice3.services.installation_proxy import InstallationProxyService

# Over TCP the iOS version is unknown before the session starts, so pymobiledevice3 falls back
# to the pre-iOS-7 ValidatePair request, which modern iOS answers by hanging up.
L.LockdownClient.product_version = property(lambda s: (s.all_values or {}).get("ProductVersion") or "17.0")


async def main(udid: str, target: str, apps: list[str]) -> None:
    if target == "usb":
        ld = await L.create_using_usbmux(serial=udid)
    else:
        rec = plistlib.loads(Path(f"/var/lib/lockdown/{udid}.plist").read_bytes())
        ld = await L.create_using_tcp(hostname=target, identifier=udid, pair_record=rec, autopair=False)
    proxy = InstallationProxyService(lockdown=ld)
    for app in apps:
        print(f"  installing {Path(app).name}...", flush=True)
        await proxy.install_from_local(Path(app), developer=True)
        print("  ok", flush=True)


asyncio.run(main(sys.argv[1], sys.argv[2], sys.argv[3:]))
