"""Esegue un comando su un desktop di Windows separato: le sue finestre non compaiono a schermo.

Serve per le prove (selftest, `prova_finestre.py`) mentre si usa il PC. Il comando e tutti i
programmi che avvia stanno su quel desktop e vengono chiusi insieme, anche allo scadere del tempo.

    python scripts/desktop_nascosto.py [--limite secondi] comando argomenti...
"""

import ctypes
import subprocess
import sys
from ctypes import wintypes

NAME = "ChrustProve"
user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)


class STARTUPINFO(ctypes.Structure):
    _fields_ = [
        ("cb", wintypes.DWORD), ("lpReserved", wintypes.LPWSTR), ("lpDesktop", wintypes.LPWSTR),
        ("lpTitle", wintypes.LPWSTR), ("dwX", wintypes.DWORD), ("dwY", wintypes.DWORD),
        ("dwXSize", wintypes.DWORD), ("dwYSize", wintypes.DWORD),
        ("dwXCountChars", wintypes.DWORD), ("dwYCountChars", wintypes.DWORD),
        ("dwFillAttribute", wintypes.DWORD), ("dwFlags", wintypes.DWORD),
        ("wShowWindow", wintypes.WORD), ("cbReserved2", wintypes.WORD),
        ("lpReserved2", ctypes.c_void_p), ("hStdInput", wintypes.HANDLE),
        ("hStdOutput", wintypes.HANDLE), ("hStdError", wintypes.HANDLE),
    ]


class PROCESS_INFORMATION(ctypes.Structure):
    _fields_ = [("hProcess", wintypes.HANDLE), ("hThread", wintypes.HANDLE),
                ("dwProcessId", wintypes.DWORD), ("dwThreadId", wintypes.DWORD)]


class LIMITS(ctypes.Structure):
    """JOBOBJECT_EXTENDED_LIMIT_INFORMATION: interessa solo il campo dei limiti."""
    _fields_ = [("PerProcessUserTimeLimit", ctypes.c_int64), ("PerJobUserTimeLimit", ctypes.c_int64),
                ("LimitFlags", wintypes.DWORD), ("MinimumWorkingSetSize", ctypes.c_size_t),
                ("MaximumWorkingSetSize", ctypes.c_size_t), ("ActiveProcessLimit", wintypes.DWORD),
                ("Affinity", ctypes.c_size_t), ("PriorityClass", wintypes.DWORD),
                ("SchedulingClass", wintypes.DWORD), ("IoInfo", ctypes.c_uint64 * 6),
                ("ProcessMemoryLimit", ctypes.c_size_t), ("JobMemoryLimit", ctypes.c_size_t),
                ("PeakProcessMemoryUsed", ctypes.c_size_t), ("PeakJobMemoryUsed", ctypes.c_size_t)]


def main():
    args = sys.argv[1:]
    limit = None
    if args[:1] == ["--limite"]:
        limit, args = int(args[1]), args[2:]
    if not args:
        sys.exit(__doc__)
    user32.CreateDesktopW.restype = wintypes.HANDLE
    user32.CreateDesktopW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR, ctypes.c_void_p,
                                      wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p]
    desktop = user32.CreateDesktopW(NAME, None, None, 0, 0x10000000, None)
    if not desktop:
        sys.exit(f"desktop non creato: errore {ctypes.get_last_error()}")
    # tutto cio' che il comando avvia finisce con lui
    kernel32.CreateJobObjectW.restype = wintypes.HANDLE
    job = kernel32.CreateJobObjectW(None, None)
    limits = LIMITS(LimitFlags=0x2000)  # chiusi quando si chiude il gruppo
    kernel32.SetInformationJobObject(wintypes.HANDLE(job), 9, ctypes.byref(limits), ctypes.sizeof(limits))
    kernel32.GetStdHandle.restype = wintypes.HANDLE
    si = STARTUPINFO(cb=ctypes.sizeof(STARTUPINFO), lpDesktop=f"WinSta0\\{NAME}", dwFlags=0x100)
    for field, which in (("hStdInput", -10), ("hStdOutput", -11), ("hStdError", -12)):
        h = kernel32.GetStdHandle(which)
        if h:
            kernel32.SetHandleInformation(wintypes.HANDLE(h), 1, 1)
        setattr(si, field, h)
    pi = PROCESS_INFORMATION()
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(args))
    suspended = 0x4
    if not kernel32.CreateProcessW(None, line, None, None, True, suspended, None, None,
                                   ctypes.byref(si), ctypes.byref(pi)):
        sys.exit(f"comando non avviato: errore {ctypes.get_last_error()}")
    kernel32.AssignProcessToJobObject(wintypes.HANDLE(job), wintypes.HANDLE(pi.hProcess))
    kernel32.ResumeThread(wintypes.HANDLE(pi.hThread))
    wait = 0xFFFFFFFF if limit is None else limit * 1000
    late = kernel32.WaitForSingleObject(wintypes.HANDLE(pi.hProcess), wait) != 0
    code = wintypes.DWORD(124)
    if not late:
        kernel32.GetExitCodeProcess(wintypes.HANDLE(pi.hProcess), ctypes.byref(code))
    kernel32.TerminateJobObject(wintypes.HANDLE(job), 1)
    kernel32.CloseHandle(wintypes.HANDLE(job))
    user32.CloseDesktop(wintypes.HANDLE(desktop))
    sys.exit(code.value)


if __name__ == "__main__":
    main()
