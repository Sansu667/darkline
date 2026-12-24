"""Checks an .exe's delay-load tables: every stub must hand its loader a slot of its own DLL's."""
import struct, sys
import pefile

for path in sys.argv[1:]:
    pe = pefile.PE(path, fast_load=True)
    d = pe.OPTIONAL_HEADER.DATA_DIRECTORY[13]
    print(f"== {path}: delay-load directory at {d.VirtualAddress:#x}, {d.Size} bytes")
    descs = {}
    rva = d.VirtualAddress
    while rva:
        f = struct.unpack("<8I", pe.get_data(rva, 32))
        if not f[1]:
            break
        names, i = [], 0
        while (q := struct.unpack("<Q", pe.get_data(f[4] + 8 * i, 8))[0]):
            names.append(f"#{q & 0xFFFF}" if q >> 63 else pe.get_string_at_rva(q + 2).decode())
            i += 1
        descs[rva] = (pe.get_string_at_rva(f[1]).decode(), f[3], names)
        print(f"  descriptor {rva:#x} {descs[rva][0]}: IAT {f[3]:#x}, INT {f[4]:#x}, {len(names)} functions")
        rva += 32
    if not descs:
        print("  nothing is delay-loaded")
        continue
    text = next(s for s in pe.sections if s.Name.startswith(b".text"))
    code, base = text.get_data(), text.VirtualAddress
    merges = {}
    for r in descs:  # lea rcx, [rip+descriptor] in each DLL's tail
        at = -1
        while (at := code.find(b"\x48\x8d\x0d", at + 1)) >= 0:
            if base + at + 7 + struct.unpack_from("<i", code, at + 3)[0] == r:
                merges[base + at] = r
    print("  tails:", {hex(a): descs[r][0] for a, r in merges.items()})
    good, bad, at = 0, [], -1
    while (at := code.find(b"\x48\x8d\x05", at + 1)) >= 0:  # lea rax, [rip+slot]; jmp tail
        if at + 12 > len(code) or code[at + 7] != 0xE9:
            continue
        slot = base + at + 7 + struct.unpack_from("<i", code, at + 3)[0]
        to = base + at + 12 + struct.unpack_from("<i", code, at + 8)[0]
        tail = next((r for a, r in merges.items() if 0 <= a - to < 128), None)
        if tail is None:
            continue
        dll, iat, names = descs[tail]
        n = (slot - iat) / 8
        if 0 <= n < len(names) and n == int(n):
            good += 1
        else:
            owner = next((f"{o[0]} {o[2][(slot - o[1]) // 8]}" for o in descs.values() if 0 <= (slot - o[1]) // 8 < len(o[2])), "no table")
            bad.append(f"stub {base + at:#x}: slot {slot:#x} is of {owner}, tail says {dll}")
    print(f"  stubs: {good} right, {len(bad)} wrong")
    print("\n".join("    " + b for b in bad[:60]))
