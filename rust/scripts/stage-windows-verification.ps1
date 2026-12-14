param(
    [Parameter(Mandatory)][string]$Evidence,
    [Parameter(Mandatory)][string]$Extracted
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$evidenceDir = (New-Item -ItemType Directory -Force $Evidence).FullName
$product = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP 'stohs-package')).FullName
$noticeRoot = (New-Item -ItemType Directory (Join-Path $product 'Notices')).FullName
$noticeInputs = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP 'stohs-notice-inputs')).FullName
$texts = @{}
$projectLicenses = (New-Item -ItemType Directory (Join-Path $product 'Licenses')).FullName
$target = 'x86_64-pc-windows-msvc'
$metadata = cargo metadata --manifest-path "$repo/rust/Cargo.toml" --format-version 1 --locked --filter-platform $target | ConvertFrom-Json
$graph = @(cargo tree --manifest-path "$repo/rust/Cargo.toml" --locked --target $target -p stohs-app -e normal,build --prefix none --format '{p}|{l}|{f}')
$graph | Set-Content (Join-Path $evidenceDir 'windows-release-feature-tree.txt')
$runtime = @(cargo tree --manifest-path "$repo/rust/Cargo.toml" --locked --target $target -p stohs-app -e normal --prefix none --format '{p}|{l}|{f}')
$runtimeIds = @{}
foreach ($line in $runtime) {
    if ($line -match '^(\S+ v[^ |]+)') { $runtimeIds[$Matches[1]] = $true }
}

# Some crate archives omit the shared license text at their repository root.
$shared = @{
    'AccessKit' = @('AccessKit/accesskit', 'f3026222559c7f5f46d8f25cb7404de68eb149f0',
        '23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3', '62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a')
    'egui' = @('emilk/egui', '21a8dcf42b84f2e8cbdcfd8b2b414488535d0d67',
        '95ca92f5f8ea5231f1580b3a2a799e8260af3114b900e1def5355a7f44bcf60c', '8173d5c29b4f956d532781d2b86e4e30f83e6b7878dce18c919451d6ba707c90')
    'profiling' = @('aclysma/profiling', '8271551172eb6fa4cba47369aedd93790c623df9',
        'c8167fdeeed46d3f244d3f85c5bf998ce889343691c32be2c61a8bc4b5c08333', '10d30a673cd5e9349bdc02aeb48f14b3386d27d0da32df8f0a555d4aa16aa551')
}
$sharedCrates = @{
    accesskit = 'AccessKit'; accesskit_consumer = 'AccessKit'; accesskit_windows = 'AccessKit'
    ecolor = 'egui'; egui = 'egui'; emath = 'egui'; epaint = 'egui'
    profiling = 'profiling'
}
$notices = @(
    foreach ($crate in $metadata.packages) {
        if (-not $crate.source -or -not $runtimeIds.ContainsKey("$($crate.name) v$($crate.version)")) { continue }
        $root = Split-Path $crate.manifest_path
        $folder = New-Item -ItemType Directory (Join-Path $noticeInputs "$($crate.name)-$($crate.version)")
        $files = @(Get-ChildItem -LiteralPath $root -File | Where-Object {
            $_.Name -match '^(LICEN[CS]E|UNLICENSE|COPYRIGHT|COPYING|NOTICE|AUTHORS)([-_.]|$)'
        })
        if ($files.Count) { $files | Copy-Item -Destination $folder.FullName }
        if ($crate.license_file) {
            Copy-Item -LiteralPath (Join-Path $root $crate.license_file) -Destination $folder.FullName -Force
        }
        if ($sharedCrates.ContainsKey($crate.name)) {
            $remote, $sha, $mit, $apache = $shared[$sharedCrates[$crate.name]]
            $vcs = Get-Content -LiteralPath (Join-Path $root '.cargo_vcs_info.json') -Raw | ConvertFrom-Json
            if ($vcs.git.sha1 -eq $sha) {
                foreach ($kind in @('MIT', 'APACHE')) {
                    $name = "LICENSE-$kind"
                    $destination = Join-Path $folder.FullName $name
                    $file = Join-Path $noticeInputs "$($sharedCrates[$crate.name])-$name.txt"
                    if (-not (Test-Path -LiteralPath $file)) {
                        Invoke-WebRequest -Uri "https://raw.githubusercontent.com/$remote/$sha/$name" -OutFile $file
                        $expected = if ($kind -eq 'MIT') { $mit } else { $apache }
                        if ((Get-FileHash -LiteralPath $file).Hash -ne $expected) { throw "Upstream notice hash changed for $remote $name" }
                    }
                    Copy-Item -LiteralPath $file -Destination $destination
                }
            }
        }
        # Share only byte-identical files. Keep each original filename and crate association.
        $references = @(
            foreach ($inputFile in Get-ChildItem -LiteralPath $folder.FullName -File) {
                $digest = (Get-FileHash -LiteralPath $inputFile.FullName).Hash
                if (!$texts.ContainsKey($digest)) {
                    $texts[$digest] = 'notice-{0:D3}.txt' -f ($texts.Count + 1)
                    Copy-Item -LiteralPath $inputFile.FullName -Destination (Join-Path $noticeRoot $texts[$digest])
                }
                [ordered]@{ Original = $inputFile.Name; File = $texts[$digest]; SHA256 = $digest }
            }
        )
        [ordered]@{
            Name = $crate.name
            Version = $crate.version
            License = $crate.license
            Source = $crate.source
            Repository = $crate.repository
            Notices = $references
        }
    }
)
$notices | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $noticeRoot 'index.json')
$missing = @($notices | Where-Object { -not $_.Notices.Count } | ForEach-Object { "$($_.Name)@$($_.Version)" })
$missing | Set-Content (Join-Path $evidenceDir 'notices-needing-review.txt')
if ($missing.Count) { throw ('Missing Windows package notices: ' + ($missing -join ', ')) }

$exe = Get-Item -LiteralPath "$repo/rust/target/release/Stohs.exe"
$version = $exe.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Stohs.exe lacks a release version resource' }
$appVersion = ($metadata.packages | Where-Object name -eq 'stohs-app').version
if ($version -cne $appVersion) { throw "Stohs.exe version $version differs from stohs-app $appVersion" }
Copy-Item -LiteralPath $exe.FullName -Destination $product
Copy-Item -LiteralPath "$repo/LICENSE.txt", "$repo/NOTICE.md", "$repo/PRIVACY.md" -Destination $product
Copy-Item -LiteralPath "$repo/Licenses/ShareX_license.txt", "$repo/Licenses/dotnet-known-colors-license.txt" -Destination $projectLicenses
New-Item -ItemType File (Join-Path $product 'Portable') | Out-Null
$package = Join-Path $evidenceDir "Stohs-$version-portable-x64.zip"
$source = Join-Path $evidenceDir "Stohs-$version-corresponding-source.zip"
$tree = Join-Path $env:RUNNER_TEMP 'stohs-tracked-source.zip'
$sourceRoot = Join-Path $env:RUNNER_TEMP 'stohs-corresponding-source'
git -C $repo archive --format zip "--output=$tree" $env:GITHUB_SHA
Expand-Archive -LiteralPath $tree -DestinationPath $sourceRoot
Push-Location (Join-Path $sourceRoot 'rust')
try {
    $cargoConfig = cargo vendor --locked --versioned-dirs vendor
    New-Item -ItemType Directory -Force '.cargo' | Out-Null
    $cargoConfig | Add-Content '.cargo/config.toml'
    cargo metadata --locked --offline --format-version 1 --filter-platform $target | Out-Null
} finally { Pop-Location }
tar.exe -a -cf $source -C $sourceRoot .
@"
Stohs $version for Windows x64, commit $env:GITHUB_SHA.
Download Stohs-$version-corresponding-source.zip from https://github.com/$env:GITHUB_REPOSITORY/releases/tag/v$version.
Build from rust with cargo build --release --locked --offline -p stohs-app using the recorded rustc version and Microsoft C++ build tools for $target. The installer recipe is rust/installer/Stohs.iss.
Cargo.lock records the dependency versions and source archive checksums.
See build-identity.json in the same release for the Windows image and build tool versions.
"@ | Set-Content (Join-Path $product 'SOURCE.txt')
$hashes = foreach ($file in Get-ChildItem -LiteralPath $product -Recurse -File) {
    [ordered]@{ Path = [IO.Path]::GetRelativePath($product, $file.FullName); SHA256 = (Get-FileHash -LiteralPath $file.FullName).Hash }
}
$hashes | ConvertTo-Json | Set-Content (Join-Path $evidenceDir 'package-files.json')
$zip = Get-Item -LiteralPath "$env:ProgramFiles/7-Zip/7z.exe"
Push-Location $product
try {
    # Standard Deflate, readable by Explorer and Expand-Archive.
    & $zip.FullName a -tzip -mm=Deflate -mx=9 $package '*'
    if ($LASTEXITCODE -ne 0) { throw "Portable archive failed with exit code $LASTEXITCODE" }
} finally { Pop-Location }
Expand-Archive -LiteralPath $package -DestinationPath $Extracted
foreach ($file in $hashes) {
    if ((Get-FileHash -LiteralPath (Join-Path $Extracted $file.Path)).Hash -ne $file.SHA256) {
        throw "Extracted package hash mismatch: $($file.Path)"
    }
}

$index = @(Get-Content -LiteralPath (Join-Path $Extracted 'Notices/index.json') -Raw | ConvertFrom-Json)
if ($index.Count -ne $notices.Count) { throw 'Incomplete notice index' }
$referenceCount = 0
for ($i = 0; $i -lt $index.Count; $i++) {
    $entry = $index[$i]
    if ($entry.Name -cne $notices[$i].Name -or $entry.Version -cne $notices[$i].Version) {
        throw "Unexpected crate at notice index $i"
    }
    $sourceDir = Join-Path $noticeInputs "$($entry.Name)-$($entry.Version)"
    $originals = @(Get-ChildItem -LiteralPath $sourceDir -File)
    if (!$originals.Count -or $entry.Notices.Count -ne $originals.Count) { throw "Incomplete notices for $sourceDir" }
    foreach ($original in $originals) {
        $match = @($entry.Notices | Where-Object Original -CEQ $original.Name)
        $expected = (Get-FileHash -LiteralPath $original.FullName).Hash
        if ($match.Count -ne 1 -or $match[0].SHA256 -ne $expected -or
            (Get-FileHash -LiteralPath (Join-Path $Extracted "Notices/$($match[0].File)")).Hash -ne $expected) {
            throw "Notice mismatch for $($original.FullName)"
        }
        $referenceCount++
    }
}
Write-Host "Portable ZIP bytes=$((Get-Item $package).Length) crates=$($index.Count) notices=$referenceCount unique=$($texts.Count)"

$inno = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6'
$compiler = Get-Item -LiteralPath (Join-Path $inno 'ISCC.exe')
$innoLicense = (Get-Item -LiteralPath (Join-Path $inno 'license.txt')).FullName
& $compiler.FullName "/DStohsVersion=$version" "/DPackageDir=$product" "/DInnoLicense=$innoLicense" "/O$evidenceDir" "$repo/rust/installer/Stohs.iss" |
    Tee-Object -Variable compilerOutput
$innoVersion = if (($compilerOutput -join "`n") -match '(?m)^Compiler engine version: Inno Setup ([0-9.]+)') { $Matches[1] }
$installer = Get-Item -LiteralPath (Join-Path $evidenceDir "Stohs-$version-setup-x64.exe")
python "$PSScriptRoot/verify_windows_icons.py" $exe.FullName $installer.FullName
if ($LASTEXITCODE -ne 0) { throw 'Windows icon verification failed' }
$package, $installer.FullName, $source | ForEach-Object {
    $asset = Get-FileHash -LiteralPath $_
    '{0}  {1}' -f $asset.Hash.ToLowerInvariant(), (Split-Path $asset.Path -Leaf)
} | Set-Content -Encoding ascii (Join-Path $evidenceDir 'SHA256SUMS.txt')

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$dumpbin = & $vswhere -latest -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
if (-not $dumpbin) { throw 'dumpbin was unavailable on the Windows build runner' }
$imports = @(& $dumpbin /DEPENDENTS /IMPORTS $exe.FullName)
$imports | Set-Content (Join-Path $evidenceDir 'native-imports.txt')
$normalImports = ($imports -join "`n") -split 'Image has the following delay load dependencies:|Section contains the following imports:', 2
$normalImports = $normalImports[0]
if ($normalImports -match '(?i)\b(mfplat|mfreadwrite|vcruntime140(?:_1)?)\.dll\b') {
    throw 'The portable executable has a mandatory import of an optional Windows component'
}
# The PE header identifies the linker that produced the binary; dumpbin can come from a different MSVC installation.
$pe = [System.IO.File]::ReadAllBytes($exe.FullName)
$optionalHeader = [BitConverter]::ToInt32($pe, 0x3c) + 24
$linkerVersion = "$($pe[$optionalHeader + 2]).$($pe[$optionalHeader + 3])"

[ordered]@{
    Commit = $env:GITHUB_SHA
    Run = $env:GITHUB_RUN_ID
    Attempt = $env:GITHUB_RUN_ATTEMPT
    RunnerImage = $env:ImageVersion
    Windows = [Runtime.InteropServices.RuntimeInformation]::OSDescription
    Target = $target
    Rust = (rustc --version --verbose) -join [Environment]::NewLine
    VisualStudio = (& $vswhere -latest -property installationVersion)
    Version = $version
    InnoSetup = $innoVersion
    PELinkerVersion = $linkerVersion
    DumpbinVersion = (Get-Item -LiteralPath $dumpbin).VersionInfo.ProductVersion
    CargoLockSha256 = (Get-FileHash -LiteralPath "$repo/rust/Cargo.lock").Hash
    ExeSha256 = (Get-FileHash -LiteralPath $exe.FullName).Hash
    ExeBytes = $exe.Length
    ExeSignature = (Get-AuthenticodeSignature -LiteralPath $exe.FullName).Status.ToString()
    Installer = $installer.Name
    InstallerSha256 = (Get-FileHash -LiteralPath $installer.FullName).Hash
    InstallerSignature = (Get-AuthenticodeSignature -LiteralPath $installer.FullName).Status.ToString()
    Package = Split-Path $package -Leaf
    PackageBytes = (Get-Item $package).Length
    SevenZipVersion = $zip.VersionInfo.FileVersion
    PackageSha256 = (Get-FileHash -LiteralPath $package).Hash
    SourceArchive = Split-Path $source -Leaf
    SourceArchiveSha256 = (Get-FileHash -LiteralPath $source).Hash
    MissingRuntimeNotices = $missing
} | ConvertTo-Json | Set-Content (Join-Path $evidenceDir 'build-identity.json')
Copy-Item -LiteralPath $exe.FullName -Destination $evidenceDir
