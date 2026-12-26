@rem SPDX-License-Identifier: MIT
@rem Copyright (c) 2026 Hiroki Kawakami
@rem
@rem Builds the library for Windows, in a command prompt of Visual Studio for x64.

cd /d "%~dp0"
@rem Objects would tell where they were made.
set CL=/experimental:deterministic /pathmap:"%cd%"=.
cl /nologo /O1 /GS- /Zl /DLINKTEST_DLL /c /Folinktest.obj linktest.c || exit /b 1
link /nologo /dll /noentry /nodefaultlib /Brepro /out:linktest.dll /implib:linktest.lib linktest.obj || exit /b 1
cl /nologo /O1 /GS- /Zl /MT /c /Folinktest.obj linktest.c || exit /b 1
lib /nologo /Brepro /out:linktest-static.lib linktest.obj || exit /b 1
del linktest.obj linktest.exp
