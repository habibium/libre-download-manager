"""Finds the compiled modules among the libraries of the app, and keeps what was compiled from archives.

Python runs this at every start, before it can unpack anything."""

import _imp
import marshal
import os
import sys
import zipimport

# From where importlib has them. That is a package, which would have to be unpacked first.
from _frozen_importlib import ModuleSpec
from _frozen_importlib_external import ExtensionFileLoader


class Libraries:
    """Android unpacks only files that are called lib*.so."""

    @staticmethod
    def find_spec(name, path=None, target=None):
        file = f"{sys.prefix}/libpy_{name}.so"
        if path is None and os.path.exists(file):
            return ModuleSpec(name, ExtensionFileLoader(name, file), origin=file)


def keep_compiled(folder):
    """An archive holds no compiled modules, and to compile yt-dlp takes seconds at every start."""
    # Only now, because it is found among the libraries.
    import zlib

    compile_source = zipimport._compile_source
    key = int.from_bytes(sys.version.encode()[:8], "little")

    def load(pathname, source, *more):
        # Without the archive, so that a newer one replaces what is there.
        place = next((pathname[len(archive) + 1 :] for archive in sys.path if pathname.startswith(f"{archive}/")), None)
        if place is None:
            return compile_source(pathname, source, *more)
        file = f"{folder}/{place.replace('/', '.')}c"
        head = _imp.source_hash(key, source)
        try:
            with open(file, "rb") as kept:
                if kept.read(8) == head:
                    return marshal.loads(zlib.decompress(kept.read()))
        except (OSError, ValueError, EOFError, TypeError, zlib.error):
            pass
        code = compile_source(pathname, source, *more)
        temporary = f"{file}.{os.getpid()}"
        try:
            with open(temporary, "xb") as new:
                new.write(head + zlib.compress(marshal.dumps(code), 1))
            os.replace(temporary, file)
        except OSError:
            pass
        return code

    zipimport._compile_source = load


sys.meta_path.append(Libraries)
if cache := os.environ.pop("LDM_COMPILED", None):
    keep_compiled(cache)
