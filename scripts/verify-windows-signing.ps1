# Verifies that Windows release artifacts are validly Authenticode-signed.
# Checks the installer and, when supplied, the main executables inside the
# portable zip (Velopack signs the packed exe files when --signParams is set).
param(
    [Parameter(Mandatory)][string]$Path,
    [string]$PortableZip = ''
)
$ErrorActionPreference = 'Stop'

function Assert-Signed([string]$File) {
    if (-not (Test-Path -LiteralPath $File)) {
        throw "missing signed artifact: $File"
    }
    $sig = Get-AuthenticodeSignature -FilePath $File
    if ($sig.Status -ne 'Valid') {
        throw "Authenticode signature is not valid for $File ($($sig.Status): $($sig.StatusMessage))"
    }
    Write-Host "verified Authenticode signature: $File ($($sig.SignerCertificate.Subject))"
}

Assert-Signed $Path

if ($PortableZip) {
    if (-not (Test-Path -LiteralPath $PortableZip)) {
        throw "missing portable zip: $PortableZip"
    }
    $tmp = Join-Path $env:RUNNER_TEMP ("nitroclip-portable-check-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force $tmp | Out-Null
    try {
        Expand-Archive -LiteralPath $PortableZip -DestinationPath $tmp -Force
        foreach ($name in @('nitroclip.exe', 'NitroWake.exe')) {
            $found = Get-ChildItem -Path $tmp -Recurse -Filter $name -File | Select-Object -First 1
            if ($found) { Assert-Signed $found.FullName }
            elseif ($name -eq 'nitroclip.exe') { throw "portable zip has no $name to verify" }
        }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
}
