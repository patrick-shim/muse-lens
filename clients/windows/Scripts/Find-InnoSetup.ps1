# The compiler of Inno Setup 6, installed for everyone or only for this user.
$found = ${env:ProgramFiles(x86)}, "$env:LOCALAPPDATA\Programs" | Where-Object { $_ } |
    ForEach-Object { Join-Path $_ 'Inno Setup 6/ISCC.exe' } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (!$found) { throw 'Missing: Inno Setup 6, in its standard location for everyone or for this user.' }
$found
