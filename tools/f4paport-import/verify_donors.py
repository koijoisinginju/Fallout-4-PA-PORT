"""Load the reviewed add-on HKX decoder from the configured tool directory."""
from importlib import import_module
from types import ModuleType
import sys


def load_decoder(addon):
    for name, path in (("_t45_local_decoder", addon), ("_t45_local_decoder.hkx", addon / "hkx")):
        mod = ModuleType(name)
        mod.__path__ = [str(path)]
        sys.modules[name] = mod
    return import_module("_t45_local_decoder.hkx.anim_fo4")
