$ErrorActionPreference = 'Stop'
$report = New-Item -ItemType Directory -Force (Join-Path $PWD 'audit-evidence')
$stage = New-Item -ItemType Directory -Force (Join-Path $env:RUNNER_TEMP 'stohs-pair')
$identity = [ordered]@{
    CSharp = (git rev-parse 9249760)
    RustBase = (git rev-parse 200816d)
    Workflow = (git rev-parse HEAD)
    PatchHash = (Get-FileHash audit-runner/rust-staging.patch).Hash
    UiAuditHash = (Get-FileHash audit-runner/ui_audit.rs.fixture).Hash
    RunnerImage = $env:ImageVersion
    Processor = $env:PROCESSOR_IDENTIFIER
}
$identity | ConvertTo-Json | Set-Content (Join-Path $report 'identity.json') -Encoding utf8
git diff --exit-code 9249760 -- . ':!rust' ':!docs/rust-rewrite' ':!.github/workflows/rust-verify.yml' ':!.github/workflows/migration-audit.yml' ':!audit-runner'
if ($LASTEXITCODE) { throw 'C# baseline differs' }
git apply --check audit-runner/rust-staging.patch
if ($LASTEXITCODE) { throw 'Rust snapshot patch preflight failed' }
git apply audit-runner/rust-staging.patch
if ($LASTEXITCODE) { throw 'Rust snapshot patch could not be applied' }
Copy-Item audit-runner/ui_audit.rs.fixture rust/crates/stohs-ui/tests/ui_audit.rs
dotnet build Stohs.sln -c Release -p:Platform=x64 *> (Join-Path $report 'csharp-build.log')
if ($LASTEXITCODE) { Get-Content (Join-Path $report 'csharp-build.log') -Tail 40; throw 'C# Release build failed' }
$csharpStage = New-Item -ItemType Directory -Force (Join-Path $stage 'csharp')
Get-ChildItem 'Stohs/bin/Release/win-x64' -Force | Where-Object Name -ne 'Stohs' | Copy-Item -Destination $csharpStage -Recurse -Force
New-Item -ItemType File -Force (Join-Path $csharpStage 'Portable') | Out-Null
Push-Location rust
try {
    cargo build --release --locked -p stohs-app *> (Join-Path $report 'rust-build.log')
    if ($LASTEXITCODE) { Get-Content (Join-Path $report 'rust-build.log') -Tail 40; throw 'Rust Release build failed' }
    $rustStage = New-Item -ItemType Directory -Force (Join-Path $stage 'rust')
    Copy-Item target/release/Stohs.exe $rustStage
    New-Item -ItemType File -Force (Join-Path $rustStage 'Portable') | Out-Null
    if ($env:AUDIT_PROBES_ONLY -ne '1') {
        $codes = [ordered]@{}
        cargo fmt --all -- --check *> (Join-Path $report 'rust-fmt.log')
        $codes['fmt'] = $LASTEXITCODE
        cargo clippy --workspace --all-targets --locked -- -D warnings *> (Join-Path $report 'rust-clippy.log')
        $codes['clippy'] = $LASTEXITCODE
        cargo test --workspace --locked *> (Join-Path $report 'rust-tests.log')
        $codes['tests'] = $LASTEXITCODE
        cargo tree --locked -p stohs-app --target x86_64-pc-windows-msvc -e normal,build,features *> (Join-Path $report 'rust-release-graph.txt')
        $codes['release-graph'] = $LASTEXITCODE
        $codes | ConvertTo-Json | Set-Content (Join-Path $report 'rust-automated-exit-codes.json') -Encoding utf8
    }
} finally { Pop-Location }
$inventory = foreach ($variant in 'csharp','rust') {
    $folder = Join-Path $stage $variant
    $exe = Join-Path $folder 'Stohs.exe'
    $files = Get-ChildItem $folder -File -Recurse
    [pscustomobject]@{
        Variant = $variant
        ExeBytes = (Get-Item $exe).Length
        ExeHash = (Get-FileHash $exe).Hash
        TotalBytes = ($files | Measure-Object Length -Sum).Sum
        Files = $files.Count
    }
}
$inventory | ConvertTo-Json | Set-Content (Join-Path $report 'release-inventory.json') -Encoding utf8
