"""Temporary system CA trust inside the owned, rooted GitHub Android emulator.

The application retains its normal TLS validation and system-only trust policy.
Android 14+ reads the Conscrypt APEX store in application mount namespaces; bind
the copied store in the owning zygotes before starting the application. Nothing
is installed on a physical device or included in the distributed APK.
"""
from __future__ import annotations

from contextlib import contextmanager
import os
from pathlib import Path
import re
import shlex
import subprocess
import uuid


@contextmanager
def trusted_emulator_ca(certificate: Path, adb):
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Native CA installation is restricted to the owned CI emulator")
    serial = adb("get-serialno").strip()
    if not re.fullmatch(r"emulator-\d+", serial) or adb("shell", "getprop", "ro.kernel.qemu").strip() != "1":
        raise RuntimeError("Refusing to change certificate trust outside a disposable emulator")
    adb("root")
    adb("wait-for-device")
    if adb("shell", "id", "-u").strip() != "0":
        raise RuntimeError("The owned native acceptance emulator must support adb root")
    cert_hash = subprocess.check_output(["openssl", "x509", "-in", str(certificate),
                                        "-subject_hash_old", "-noout"], text=True).strip()
    if not re.fullmatch(r"[0-9a-f]{8}", cert_hash):
        raise RuntimeError("Invalid temporary CA subject hash")
    directory = "/data/local/tmp/ex-agent-ca-" + uuid.uuid4().hex
    target = adb("shell", "if [ -d /apex/com.android.conscrypt/cacerts ]; then "
                 "echo /apex/com.android.conscrypt/cacerts; else echo /system/etc/security/cacerts; fi").strip()
    if target not in {"/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts"}:
        raise RuntimeError("Unexpected emulator system CA store")
    mounted = []
    try:
        adb("shell", "mkdir -m 755 " + shlex.quote(directory))
        adb("shell", "cp -a " + shlex.quote(target + "/.") + " " + shlex.quote(directory + "/"))
        adb("push", str(certificate), directory + "/" + cert_hash + ".0")
        adb("shell", "chown -R root:root " + directory + " && chmod 755 " + directory +
            " && chmod 644 " + directory + "/* && chcon -R u:object_r:system_file:s0 " + directory)
        processes = [("1", "init")]
        for line in adb("shell", "ps", "-A", "-o", "PID,NAME").splitlines()[1:]:
            parts = line.split()
            if len(parts) == 2 and parts[0].isdigit() and parts[1] in {"zygote", "zygote64", "webview_zygote"}:
                processes.append((parts[0], parts[1]))
        if not any(name in {"zygote", "zygote64"} for _, name in processes):
            raise RuntimeError("No owning emulator application zygote was found")
        namespaces = set()
        for pid, _name in processes:
            namespace = adb("shell", "readlink", "/proc/" + pid + "/ns/mnt").strip()
            if namespace in namespaces:
                continue
            namespaces.add(namespace)
            adb("shell", "nsenter", "-t", pid, "-m", "--", "mount", "--bind", directory, target)
            mounted.append(pid)
            adb("shell", "nsenter", "-t", pid, "-m", "--", "test", "-r", target + "/" + cert_hash + ".0")
        yield {"system_trust": "temporary_owned_emulator_ca", "namespace_count": len(mounted)}
    finally:
        for pid in reversed(mounted):
            # These are only namespaces that this scope successfully mounted.
            subprocess.run(["adb", "shell", "nsenter", "-t", pid, "-m", "--", "umount", target],
                           capture_output=True, timeout=20)
        subprocess.run(["adb", "shell", "rm", "-rf", directory], capture_output=True, timeout=20)
