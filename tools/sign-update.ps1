# Run as the Windows release maintainer. The private key stays with the user.
[CmdletBinding()]
param(
    [switch]$Initialize,
    [string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$name = 'QuotaEdge.Windows.Update.v1'
$public = Join-Path $root 'src\update-public.hex'
$provider = [Security.Cryptography.CngProvider]::MicrosoftSoftwareKeyStorageProvider
function ConvertTo-QuotaHex([byte[]]$bytes) {
    return [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
}
if (-not [Security.Cryptography.CngKey]::Exists($name, $provider)) {
    if (-not $Initialize -or (Test-Path -LiteralPath $public)) {
        throw 'Missing update signing key. Use the original signing account. Do not replace the pinned public key.'
    }
    $create = [Security.Cryptography.CngKeyCreationParameters]::new()
    $create.Provider = $provider
    $create.KeyUsage = [Security.Cryptography.CngKeyUsages]::Signing
    # Permit encrypted key backups, never plaintext exports.
    $create.ExportPolicy = [Security.Cryptography.CngExportPolicies]::AllowExport
    $key = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, $name, $create)
} else {
    $key = [Security.Cryptography.CngKey]::Open($name, $provider)
}
try {
    $pubHex = ConvertTo-QuotaHex ($key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob))
    if ($Initialize -and -not (Test-Path -LiteralPath $public)) {
        [IO.File]::WriteAllText($public, $pubHex + [Environment]::NewLine, [Text.Encoding]::ASCII)
    }
    if ((Get-Content -Raw -LiteralPath $public).Trim() -cne $pubHex) { throw 'Wrong signing key' }
    if ($Initialize) { Write-Output 'Signing key ready. Public key verified.'; return }
    if (-not $OutputDirectory) { throw 'Specify -OutputDirectory' }
    $dir = (Get-Item -LiteralPath $OutputDirectory).FullName
    $toml = Get-Content -Raw -LiteralPath (Join-Path $root 'Cargo.toml')
    if ($toml -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') {throw 'Missing Cargo version'}
    $version = $Matches[1]
    $setup = Get-Item -LiteralPath (Join-Path $dir "QuotaEdge-$version-x64-Setup.exe")
    if ($setup.Length -lt 1 -or $setup.Length -gt 64MB -or $setup.VersionInfo.ProductVersion -ne $version) {
        throw 'Wrong installer version or size'
    }
    $hash = (Get-FileHash -LiteralPath $setup.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $message = [Text.Encoding]::ASCII.GetBytes(('QuotaEdge-Windows-x64', $version, $setup.Length, $hash, '') -join [char]10)
    $signer = [Security.Cryptography.ECDsaCng]::new($key)
    try {
        $sig = $signer.SignData($message, [Security.Cryptography.HashAlgorithmName]::SHA256)
        if ($sig.Length -ne 64 -or -not $signer.VerifyData($message, $sig, [Security.Cryptography.HashAlgorithmName]::SHA256)) {throw 'Invalid signature'}
    } finally { $signer.Dispose() }
    $data = [ordered]@{version=$version; size=$setup.Length; sha256=$hash; signature=(ConvertTo-QuotaHex $sig)}
    $manifest = Join-Path $dir 'QuotaEdge-update.json'
    [IO.File]::WriteAllText($manifest, ($data | ConvertTo-Json -Compress), [Text.Encoding]::ASCII)
    $manifestHash = (Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash.ToLowerInvariant()
    $sums = @("$hash  $($setup.Name)", "$manifestHash  QuotaEdge-update.json")
    [IO.File]::WriteAllLines((Join-Path $dir 'SHA256SUMS.txt'), $sums, [Text.Encoding]::ASCII)
    Write-Output "Signed $($setup.Name) $hash"
} finally { $key.Dispose() }
