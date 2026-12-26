# Постоянный ключ выпуска вне репозитория. Пароль защищён DPAPI текущей учётной записи Windows.
param(
    [switch] $Initialize,
    [ValidateSet('arm64-v8a', 'armeabi-v7a')] [string] $Abi
)
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:USERPROFILE '.android\ya-doma-music'
$store = Join-Path $dir 'release.p12'
$secret = Join-Path $dir 'password.dpapi'
$aliasName = 'ya-doma-music'
if ($Initialize) {
    if ((Test-Path -LiteralPath $store) -or (Test-Path -LiteralPath $secret)) {
        throw 'Файлы подписи уже существуют. Для обновления нужен старый ключ.'
    }
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $bytes = New-Object byte[] 32
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
    $password = ConvertTo-SecureString ([Convert]::ToBase64String($bytes)) -AsPlainText -Force
    [Array]::Clear($bytes, 0, $bytes.Length)
    ConvertFrom-SecureString $password | Set-Content -LiteralPath $secret -Encoding ascii
} elseif (-not $Abi) {
    throw 'Укажите -Abi arm64-v8a или -Abi armeabi-v7a.'
}
$env:ANDROID_KEYSTORE_PATH = $store
$env:ANDROID_KEY_ALIAS = $aliasName
$secure = Get-Content -LiteralPath $secret | ConvertTo-SecureString
$env:ANDROID_KEYSTORE_PASSWORD = [Net.NetworkCredential]::new('', $secure).Password
try {
    if ($Initialize) {
        & "$env:JAVA_HOME\bin\keytool.exe" -genkeypair -keystore $store -storetype PKCS12 -storepass:env ANDROID_KEYSTORE_PASSWORD -alias $aliasName -keyalg RSA -keysize 3072 -validity 12000 -dname 'CN=Ya Doma Music, O=wendercurent'
        if ($LASTEXITCODE) { throw 'Не удалось создать постоянный ключ.' }
        Write-Output "Ключ создан. Сохраните резервную копию хранилища и пароля из $dir."
    }
    if ($Abi) {
        & "$PSScriptRoot\..\android\build.ps1" -ReleaseSigning -Abi $Abi
        if ($LASTEXITCODE) { throw 'Не удалось собрать APK выпуска.' }
    }
} finally {
    $env:ANDROID_KEYSTORE_PASSWORD = $null
    $secure.Dispose()
}
