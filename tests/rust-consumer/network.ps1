param([string]$Python, [string]$Client, [string]$Work,
    [ValidateSet('disabled','enabled')][string]$NativeTls = 'disabled')
$ErrorActionPreference = 'Stop'
# Ephemeral local test certificates. No system trust store or external service.
$authority = [Security.Cryptography.RSA]::Create(2048)
$private = [Security.Cryptography.RSA]::Create(2048)
$ca = [Security.Cryptography.X509Certificates.CertificateRequest]::new(
    'CN=Gua local test authority', $authority, 'SHA256', [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$ca.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($true,$false,0,$true))
$now = [DateTimeOffset]::UtcNow
$root = $ca.CreateSelfSigned($now.AddDays(-1),$now.AddDays(2))
$leaf = [Security.Cryptography.X509Certificates.CertificateRequest]::new(
    'CN=localhost', $private, 'SHA256', [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$names = [Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
$names.AddDnsName('localhost')
$leaf.CertificateExtensions.Add($names.Build())
$cert = $leaf.Create($root,$now.AddHours(-1),$now.AddDays(1),[byte[]](1,2,3))
try {
    $root.ExportCertificatePem() | Set-Content -Encoding ascii -LiteralPath (Join-Path $Work 'ca.pem')
    $cert.ExportCertificatePem() | Set-Content -Encoding ascii -LiteralPath (Join-Path $Work 'localhost.pem')
    $private.ExportPkcs8PrivateKeyPem() | Set-Content -Encoding ascii -LiteralPath (Join-Path $Work 'localhost.key')
    & $Python -B (Join-Path $PSScriptRoot 'network.py') $Client $Work $NativeTls
    if ($LASTEXITCODE) { throw "Rust TLS probe failed ($LASTEXITCODE)" }
} finally {
    $cert.Dispose()
    $root.Dispose()
    $authority.Dispose()
    $private.Dispose()
}
