"""Check the Windows shell icon in the app and Inno Setup against the tracked ICO."""

import ctypes as c
import struct
import sys
from pathlib import Path

kernel = c.WinDLL("kernel32", use_last_error=True)
for function in (kernel.LoadLibraryExW, kernel.FindResourceW, kernel.LoadResource, kernel.LockResource):
    function.restype = c.c_void_p


def resource(module, name, kind):
    info = c.c_void_p(kernel.FindResourceW(module, name, kind))
    if not info:
        raise c.WinError(c.get_last_error())
    size = kernel.SizeofResource(module, info)
    handle = c.c_void_p(kernel.LoadResource(module, info))
    data = kernel.LockResource(handle) if handle else None
    if not data or size <= 0:
        raise c.WinError(c.get_last_error())
    return c.string_at(data, size)


def check(path, group_name, ico):
    # LOAD_LIBRARY_AS_DATAFILE reads resources without executing the binary.
    module = c.c_void_p(kernel.LoadLibraryExW(str(path.resolve()), None, 2))
    if not module:
        raise c.WinError(c.get_last_error())
    try:
        group = resource(module, group_name, 14)  # RT_GROUP_ICON
        count = struct.unpack_from("<H", ico, 4)[0]
        if not count or group[:6] != ico[:6]:
            raise ValueError(f"{path.name} has a different icon directory")
        for i in range(count):
            width, height, size, offset = struct.unpack_from("<BB6xII", ico, 6 + 16 * i)
            w, h, image_id = struct.unpack_from("<BB10xH", group, 6 + 14 * i)
            image = resource(module, image_id, 3)  # RT_ICON
            if (w, h) != (width, height) or len(image) != size or image != ico[offset:offset + size]:
                raise ValueError(f"{path.name} does not match stohs.ico at {width or 256}px")
        print(f"{path.name} matches stohs.ico at all {count} sizes")
    finally:
        kernel.FreeLibrary(module)


if __name__ == "__main__":
    app, setup = map(Path, sys.argv[1:])
    icon = (Path(__file__).resolve().parents[1] / "assets/icons/stohs.ico").read_bytes()
    check(app, 1, icon)
    check(setup, "MAINICON", icon)
