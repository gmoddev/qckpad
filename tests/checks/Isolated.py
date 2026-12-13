"""Run an owned Windows test tree on a private desktop. Never switches desktops."""
import argparse
import ctypes as C
from ctypes import wintypes as W
import pathlib
import subprocess


class Security(C.Structure):
    _fields_ = [('Length', W.DWORD), ('Descriptor', C.c_void_p), ('Inherit', W.BOOL)]


class Startup(C.Structure):
    _fields_ = [('Size', W.DWORD), ('Reserved', W.LPWSTR), ('Desktop', W.LPWSTR),
                ('Title', W.LPWSTR), ('X', W.DWORD), ('Y', W.DWORD),
                ('Width', W.DWORD), ('Height', W.DWORD), ('XChars', W.DWORD),
                ('YChars', W.DWORD), ('Fill', W.DWORD), ('Flags', W.DWORD),
                ('Show', W.WORD), ('ReservedBytes', W.WORD), ('ReservedData', C.c_void_p),
                ('Input', W.HANDLE), ('Output', W.HANDLE), ('Error', W.HANDLE)]


class ProcessInfo(C.Structure):
    _fields_ = [('Process', W.HANDLE), ('Thread', W.HANDLE), ('Pid', W.DWORD), ('Tid', W.DWORD)]


class BasicLimits(C.Structure):
    _fields_ = [('ProcessTime', C.c_int64), ('JobTime', C.c_int64), ('Flags', W.DWORD),
                ('MinimumWorkingSet', C.c_size_t), ('MaximumWorkingSet', C.c_size_t),
                ('ActiveProcesses', W.DWORD), ('Affinity', C.c_size_t),
                ('PriorityClass', W.DWORD), ('SchedulingClass', W.DWORD)]


class Limits(C.Structure):
    _fields_ = [('Basic', BasicLimits), ('Io', C.c_uint64 * 6),
                ('ProcessMemory', C.c_size_t), ('JobMemory', C.c_size_t),
                ('PeakProcessMemory', C.c_size_t), ('PeakJobMemory', C.c_size_t)]


def Main():
    Parser = argparse.ArgumentParser()
    Parser.add_argument('--log', required=True)
    Parser.add_argument('--cwd', required=True)
    Parser.add_argument('--timeout', type=int, default=900)
    Parser.add_argument('command', nargs=argparse.REMAINDER)
    Args = Parser.parse_args()
    Command = Args.command[1:] if Args.command[:1] == ['--'] else Args.command
    if not Command:
        Parser.error('a test command is required')
    User = C.WinDLL('user32', use_last_error=True)
    Kernel = C.WinDLL('kernel32', use_last_error=True)

    def Bind(Dll, Name, Result, Parameters):
        Fn = getattr(Dll, Name)
        Fn.restype, Fn.argtypes = Result, Parameters
        return Fn

    CreateDesktop = Bind(User, 'CreateDesktopW', W.HANDLE, [W.LPCWSTR, C.c_void_p, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p])
    CloseDesktop = Bind(User, 'CloseDesktop', W.BOOL, [W.HANDLE])
    Close = Bind(Kernel, 'CloseHandle', W.BOOL, [W.HANDLE])
    CreateFile = Bind(Kernel, 'CreateFileW', W.HANDLE, [W.LPCWSTR, W.DWORD, W.DWORD, C.POINTER(Security), W.DWORD, W.DWORD, W.HANDLE])
    CreateJob = Bind(Kernel, 'CreateJobObjectW', W.HANDLE, [C.c_void_p, W.LPCWSTR])
    SetLimits = Bind(Kernel, 'SetInformationJobObject', W.BOOL, [W.HANDLE, C.c_int, C.c_void_p, W.DWORD])
    Assign = Bind(Kernel, 'AssignProcessToJobObject', W.BOOL, [W.HANDLE, W.HANDLE])
    CreateProcess = Bind(Kernel, 'CreateProcessW', W.BOOL, [W.LPCWSTR, W.LPWSTR, C.c_void_p, C.c_void_p, W.BOOL, W.DWORD, C.c_void_p, W.LPCWSTR, C.POINTER(Startup), C.POINTER(ProcessInfo)])
    Resume = Bind(Kernel, 'ResumeThread', W.DWORD, [W.HANDLE])
    Wait = Bind(Kernel, 'WaitForSingleObject', W.DWORD, [W.HANDLE, W.DWORD])
    ExitCode = Bind(Kernel, 'GetExitCodeProcess', W.BOOL, [W.HANDLE, C.POINTER(W.DWORD)])
    Terminate = Bind(Kernel, 'TerminateProcess', W.BOOL, [W.HANDLE, W.UINT])
    Desktop = Job = Log = Input = None
    Info = ProcessInfo()
    try:
        Name = 'QckPad-Tests-' + __import__('uuid').uuid4().hex
        Desktop = CreateDesktop(Name, None, None, 0, 0x00CF, None)
        if not Desktop:
            raise C.WinError(C.get_last_error())
        Job = CreateJob(None, None)
        Limit = Limits()
        Limit.Basic.Flags = 0x2000  # terminate only this owned test tree on close
        if not Job or not SetLimits(Job, 9, C.byref(Limit), C.sizeof(Limit)):
            raise C.WinError(C.get_last_error())
        Path = pathlib.Path(Args.log).resolve()
        Path.parent.mkdir(parents=True, exist_ok=True)
        Attributes = Security(C.sizeof(Security), None, True)
        Log = CreateFile(str(Path), 0x40000000, 3, C.byref(Attributes), 2, 0x80, None)
        Input = CreateFile('NUL', 0x80000000, 3, C.byref(Attributes), 3, 0x80, None)
        if Log in (None, C.c_void_p(-1).value) or Input in (None, C.c_void_p(-1).value):
            raise C.WinError(C.get_last_error())
        Start = Startup()
        Start.Size, Start.Desktop = C.sizeof(Startup), 'WinSta0\\' + Name
        Start.Flags, Start.Input, Start.Output, Start.Error = 0x100, Input, Log, Log
        Line = C.create_unicode_buffer(subprocess.list2cmdline(Command))
        if not CreateProcess(None, Line, None, None, True, 0x08000004, None, str(pathlib.Path(Args.cwd).resolve()), C.byref(Start), C.byref(Info)):
            raise C.WinError(C.get_last_error())
        if not Assign(Job, Info.Process):
            Terminate(Info.Process, 1)
            raise C.WinError(C.get_last_error())
        if Resume(Info.Thread) == 0xFFFFFFFF:
            raise C.WinError(C.get_last_error())
        Outcome = Wait(Info.Process, max(1, Args.timeout) * 1000)
        if Outcome == 258:
            raise TimeoutError('Isolated test timed out. The owned process tree will be stopped.')
        if Outcome != 0:
            raise C.WinError(C.get_last_error())
        Code = W.DWORD()
        if not ExitCode(Info.Process, C.byref(Code)):
            raise C.WinError(C.get_last_error())
        print(f'[QckPad:Test] Exit {Code.value}; log {Path}')
        return Code.value
    finally:
        if Job:
            Close(Job)
        for Handle in (Info.Thread, Info.Process, Input, Log):
            if Handle and Handle != C.c_void_p(-1).value:
                Close(Handle)
        if Desktop:
            CloseDesktop(Desktop)


if __name__ == '__main__':
    raise SystemExit(Main())
