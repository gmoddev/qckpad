# Build versioned setup, portable ZIP and checksums without a system-wide tool install.
param([switch]$SkipBuild, [string]$Executable)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Split-Path $PSScriptRoot -Parent)).Path
Set-Location $Root
$Version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -notin @("v$Version", "v$Version+qckpad")) {
    throw "Tag $env:GITHUB_REF_NAME does not match version $Version"
}
if ($Executable -and -not $SkipBuild) { throw '-Executable requires -SkipBuild' }
if (-not $SkipBuild) {
    $Cargo = if (Get-Command cargo -ErrorAction SilentlyContinue) { 'cargo' } else { Join-Path $HOME '.cargo/bin/cargo.exe' }
    & $Cargo build --release --locked -j 2
    if ($LASTEXITCODE) { throw 'Cargo build failed' }
}
$Exe = (Resolve-Path $(if ($Executable) { $Executable } else { 'target/release/QckPad.exe' })).Path
$Info = (Get-Item -LiteralPath $Exe).VersionInfo
if ($Info.ProductVersion -ne $Version -or $Info.ProductName -ne 'QckPad') {
    throw "Expected QckPad $Version, found $($Info.ProductName) $($Info.ProductVersion)"
}
New-Item -ItemType Directory -Force reports | Out-Null
python tests/checks/Portable.py $Exe --report reports/portable-imports.json
if ($LASTEXITCODE) { throw 'Portable executable validation failed' }

# Pinned, hash-checked portable compiler. Only the repository's .tools is written.
$InnoVersion = '7.1.0'
$InnoSha256 = '0362A383ED217D4C4239B5933866DD96D3EB2102737DA92F80F6057A4B40DF2F'
$Iscc = if ($env:ISCC) { $env:ISCC } else { Join-Path $Root '.tools/innosetup/ISCC.exe' }
if (-not (Test-Path -LiteralPath $Iscc)) {
    $Download = Join-Path $Root '.tools/inno-dl'
    New-Item -ItemType Directory -Force -Path $Download | Out-Null
    $Setup = Join-Path $Download "innosetup-$InnoVersion-x64.exe"
    $Tag = 'is-' + $InnoVersion.Replace('.', '_')
    Invoke-WebRequest "https://github.com/jrsoftware/issrc/releases/download/$Tag/innosetup-$InnoVersion-x64.exe" -OutFile $Setup
    if ((Get-FileHash -LiteralPath $Setup -Algorithm SHA256).Hash -ne $InnoSha256) {
        Remove-Item -LiteralPath $Setup
        throw 'Inno Setup download hash mismatch'
    }
    $Arguments = @('/PORTABLE=1', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/CURRENTUSER', '/NORESTART',
        ('/DIR=' + [char]34 + (Split-Path $Iscc) + [char]34))
    $CompilerSetup = Start-Process $Setup -ArgumentList $Arguments -WindowStyle Hidden -PassThru -Wait
    if ($CompilerSetup.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $Iscc)) {
        throw "Portable compiler extraction failed ($($CompilerSetup.ExitCode))"
    }
}
$Dist = Join-Path $Root 'dist'
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
$Stage = Join-Path $Dist ('portable-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Stage | Out-Null
try {
    Copy-Item -LiteralPath $Exe -Destination (Join-Path $Stage 'QckPad.exe')
    Copy-Item -LiteralPath LICENSE -Destination (Join-Path $Stage 'LICENSE.txt')
    Copy-Item -LiteralPath NOTICE.md -Destination $Stage
    $Zip = Join-Path $Dist "QckPad-$Version-portable.zip"
    Compress-Archive -Path (Join-Path $Stage '*') -DestinationPath $Zip -Force
} finally {
    $ResolvedStage = [IO.Path]::GetFullPath($Stage)
    if (-not $ResolvedStage.StartsWith($Dist + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Refusing cleanup outside the package staging directory'
    }
    Remove-Item -LiteralPath $ResolvedStage -Recurse -Force
}
& $Iscc /Q "/DAppVersion=$Version" "/DExePath=$Exe" installer/RENotepad.iss
if ($LASTEXITCODE) { throw 'Inno Setup compile failed' }
$Assets = @($Zip, (Join-Path $Dist "QckPad-$Version-setup.exe"))
foreach ($Asset in $Assets) {
    if (-not (Test-Path -LiteralPath $Asset)) { throw "Missing release asset $Asset" }
}
$Assets | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant())  $([IO.Path]::GetFileName($_))"
} | Set-Content -LiteralPath (Join-Path $Dist 'SHA256SUMS.txt') -Encoding utf8NoBOM
$Assets | Get-Item | Select-Object Name,Length
