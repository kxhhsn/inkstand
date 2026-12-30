# The firmware has a version of its own, which only changes when it does.
import os

Import("env")  # noqa: F821  (provided by PlatformIO)

with open("VERSION", encoding="utf-8") as file:
    version = file.read().strip()
env.Append(CPPDEFINES=[("FIRMWARE_VERSION", env.StringifyMacro(version))])  # noqa: F821

# Messages of the libraries name their source files. Do not publish where
# those are on this computer.
env.Append(CCFLAGS=["-fmacro-prefix-map=" + os.path.expanduser("~") + "=~"])  # noqa: F821
