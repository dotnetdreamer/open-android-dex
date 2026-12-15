#!/usr/bin/env python3
"""Take the private _dyld_find_unwind_sections call out of Google's adb.

    patch-adb.py <adb from platform-tools> <patched adb>

App Review rejects the reference (see adbunwind.c). In every architecture of the
file this points the one binding of that function at _oadx_find_unwind_sections
in libadbunwind.dylib, which sits next to adb, and adds that library to the ones
adb loads. No machine code changes. The result has to be signed again.

It stops, and writes nothing, if a newer adb is laid out in any other way.
"""
import struct
import sys

OLD = b"__dyld_find_unwind_sections"
NEW = b"__oadx_find_unwind_sections"
DYLIB = b"@loader_path/libadbunwind.dylib"
assert len(OLD) == len(NEW)

LC_SYMTAB, LC_SEGMENT_64, LC_DYLD_INFO_ONLY = 0x2, 0x19, 0x80000022
LC_LOAD_DYLIB = 0xC
# Every command that takes a library ordinal: load, weak, reexport, upward, lazy.
DYLIB_COMMANDS = (0xC, 0x80000018, 0x8000001F, 0x80000023, 0x20)
ARCH = {0x0100000C: "arm64", 0x01000007: "x86_64"}


def die(why):
    sys.exit(f"patch-adb: {why}")


def patch_slice(s, name):
    magic, _, _, _, ncmds, cmds_size, _, _ = struct.unpack_from("<8I", s, 0)
    if magic != 0xFEEDFACF:
        die(f"{name}: not a 64-bit Mach-O")
    dylibs, first_section, symtab, info = 0, None, None, None
    p = 32
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", s, p)
        if cmd in DYLIB_COMMANDS:
            dylibs += 1
        elif cmd == LC_SYMTAB:
            symtab = struct.unpack_from("<4I", s, p + 8)
        elif cmd == LC_DYLD_INFO_ONLY:
            info = struct.unpack_from("<10I", s, p + 8)
        elif cmd == LC_SEGMENT_64:
            for k in range(struct.unpack_from("<I", s, p + 64)[0]):
                offset = struct.unpack_from("<I", s, p + 72 + 80 * k + 48)[0]
                if offset:
                    first_section = min(first_section or offset, offset)
        p += size
    end = p
    if not symtab or not info:
        die(f"{name}: no symbol table or no LC_DYLD_INFO (chained fixups?)")

    # The name has to be in exactly two places: the symbol's own lazy binding,
    # and the string table.
    places, at = [], s.find(OLD)
    while at >= 0:
        places.append(at)
        at = s.find(OLD, at + 1)
    lazy_at, lazy_size = info[6], info[7]
    sym_at, nsyms, str_at, str_size = symtab
    binding = [a for a in places if lazy_at <= a < lazy_at + lazy_size]
    string = [a for a in places if str_at <= a < str_at + str_size]
    if len(binding) != 1 or len(string) != 1 or len(places) != 2:
        die(f"{name}: expected one lazy binding and one name, found {len(places)} places")
    binding, string = binding[0], string[0]

    # A lazy binding is: where, SET_DYLIB_ORDINAL_IMM|n, SET_SYMBOL, name, 0,
    # DO_BIND, DONE. Each carries its own library, so only this one moves.
    if s[binding - 1] != 0x40 or s[binding - 2] & 0xF0 != 0x10 or s[binding + len(OLD):binding + len(OLD) + 3] != b"\x00\x90\x00":
        die(f"{name}: the lazy binding is not laid out as expected")
    ordinal = dylibs + 1
    if ordinal > 15:
        die(f"{name}: too many libraries for a one-byte ordinal")
    s[binding - 2] = 0x10 | ordinal
    s[binding:binding + len(NEW)] = NEW

    # The symbol table says which library each undefined symbol is from.
    s[string:string + len(NEW)] = NEW
    owners = []
    for k in range(nsyms):
        q = sym_at + 16 * k
        strx, n_type, _, n_desc = struct.unpack_from("<IBBH", s, q)
        if string <= str_at + strx < string + len(NEW):
            owners.append((q, strx, n_type, n_desc))
    if len(owners) != 1 or str_at + owners[0][1] != string or owners[0][2] != 0x01:
        die(f"{name}: expected one undefined symbol with that name")
    q, _, _, n_desc = owners[0]
    struct.pack_into("<H", s, q + 6, (n_desc & 0xFF) | ordinal << 8)

    # One more library to load, in the free space after the load commands.
    path = DYLIB + b"\x00"
    size = (24 + len(path) + 7) & ~7
    if end + size > first_section or any(s[end:end + size]):
        die(f"{name}: no room for another load command")
    struct.pack_into("<6I", s, end, LC_LOAD_DYLIB, size, 24, 2, 0x10000, 0x10000)
    s[end + 24:end + 24 + len(path)] = path
    struct.pack_into("<2I", s, 16, ncmds + 1, cmds_size + size)

    if s.find(OLD) >= 0:
        die(f"{name}: the private name is still there")
    print(f"patch-adb: {name}: private call now goes to {DYLIB.decode()} (library {ordinal})")
    return s


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    data = bytearray(open(sys.argv[1], "rb").read())
    if OLD not in data:
        die("this adb has no reference to the private function; use it as it is")
    if struct.unpack_from(">I", data, 0)[0] == 0xCAFEBABE:
        for i in range(struct.unpack_from(">I", data, 4)[0]):
            cpu, _, offset, size, _ = struct.unpack_from(">5I", data, 8 + 20 * i)
            piece = patch_slice(bytearray(data[offset:offset + size]), ARCH.get(cpu, hex(cpu)))
            data[offset:offset + size] = piece
    else:
        data = patch_slice(data, ARCH.get(struct.unpack_from("<I", data, 4)[0], "thin"))
    with open(sys.argv[2], "wb") as f:
        f.write(data)


main()
