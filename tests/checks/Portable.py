"""Inspect the built PE imports without executing or installing it."""
import argparse
import hashlib
import json
from pathlib import Path
import struct

Parser = argparse.ArgumentParser()
Parser.add_argument('binary', type=Path)
Parser.add_argument('--report', type=Path, required=True)
Arguments = Parser.parse_args()
Data = Arguments.binary.read_bytes()
Pe = struct.unpack_from('<I', Data, 0x3C)[0]
if Data[:2] != b'MZ' or Data[Pe:Pe + 4] != b'PE\0\0':
    raise ValueError('Expected a Windows PE executable')
Machine, Count = struct.unpack_from('<HH', Data, Pe + 4)
Optional = Pe + 24
if Machine != 0x8664 or struct.unpack_from('<H', Data, Optional)[0] != 0x20B:
    raise ValueError('Expected an AMD64 PE32+ build')
Table = Optional + struct.unpack_from('<H', Data, Pe + 20)[0]
Sections = [struct.unpack_from('<8sIIII', Data, Table + 40 * Index) for Index in range(Count)]


def Offset(Rva):
    for Name, VirtualSize, VirtualAddress, RawSize, RawOffset in Sections:
        if VirtualAddress <= Rva < VirtualAddress + max(VirtualSize, RawSize):
            Result = RawOffset + Rva - VirtualAddress
            if Result >= len(Data):
                raise ValueError('PE RVA is outside the file')
            return Result
    raise ValueError('PE RVA has no section')


Directory = struct.unpack_from('<I', Data, Optional + 112 + 8)[0]
Position = Offset(Directory)
Imports = []
while any(Data[Position:Position + 20]):
    Name = Offset(struct.unpack_from('<I', Data, Position + 12)[0])
    Imports.append(Data[Name:Data.index(b'\0', Name)].decode('ascii'))
    Position += 20
Blocked = [Name for Name in Imports if Name.lower().startswith(('vcruntime', 'msvcp', 'msvcr'))]
if Blocked:
    raise ValueError('Separate Visual C++ runtime dependency: ' + ', '.join(Blocked))
Report = {'Machine': 'AMD64', 'Bytes': len(Data), 'Sha256': hashlib.sha256(Data).hexdigest(),
          'SeparateVCRuntimeRequired': False, 'Imports': Imports,
          'Scope': 'Direct PE imports only. Windows 10/11 system DLLs remain required; this is not a clean-machine installation test.'}
Arguments.report.parent.mkdir(parents=True, exist_ok=True)
Arguments.report.write_text(json.dumps(Report, indent=2), encoding='utf-8')
print('[QckPad:Package] AMD64 imports checked; no separate Visual C++ runtime DLL.')
