$ErrorActionPreference = 'Stop'
$report = Join-Path $PWD 'audit-evidence'
$stage = Join-Path $env:RUNNER_TEMP 'stohs-pair'
$cases = @(
    @{Variant='csharp';Language='English';Sample=1},
    @{Variant='rust';Language='English';Sample=1},
    @{Variant='rust';Language='English';Sample=2},
    @{Variant='csharp';Language='English';Sample=2},
    @{Variant='csharp';Language='Vietnamese';Sample=1},
    @{Variant='rust';Language='Vietnamese';Sample=1}
)
foreach ($case in $cases) {
    $variant = $case.Variant
    $language = $case.Language
    $root = Join-Path $report "paired-$($case.Sample)"
    powershell.exe -Sta -NoProfile -ExecutionPolicy Bypass -File audit-runner/ui-runtime-audit.ps1 -Implementation $variant -Language $language -StageRoot $stage -EvidenceRoot $root *> (Join-Path $report "$variant-$language-$($case.Sample).log")
}
foreach ($variant in 'csharp','rust') {
    powershell.exe -Sta -NoProfile -ExecutionPolicy Bypass -File audit-runner/editor-runtime-audit.ps1 -Implementation $variant -StageRoot $stage -EvidenceRoot $report *> (Join-Path $report "$variant-editor.log")
}
