# Verifies that a Windows release artifact is validly Authenticode-signed.
param(
    [Parameter(Mandatory)][string]$Path
)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Path)) { throw "missing signed artifact: $Path" }
$sig = Get-AuthenticodeSignature -FilePath $Path
if ($sig.Status -ne 'Valid') {
    throw "Authenticode signature is not valid for $Path ($($sig.Status): $($sig.StatusMessage))"
}
Write-Host "verified Authenticode signature: $Path ($($sig.SignerCertificate.Subject))"
