# © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

<#
    Menyiapkan toolchain Rust yang bisa dipakai `cargo build` dan `cargo test`.

    Latar belakang: mesin ini tidak punya MSVC link.exe dan dlltool bawaan
    toolchain -gnu gagal karena `as.exe` tidak ada. WinLibs (winget) membawa
    gcc/as/dlltool lengkap, jadi target -gnu dipakai dengan mingw itu di PATH.

    Jalankan: powershell -ExecutionPolicy Bypass -File scripts/rust-toolchain.ps1
    Idempoten: aman dijalankan berulang.
#>

$ErrorActionPreference = 'Stop'

$target = 'x86_64-pc-windows-gnu'
# Nama toolchain (bukan nama target): rustup memakai prefiks `stable-`.
$toolchain = "stable-$target"
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'

if (-not (Test-Path (Join-Path $cargoBin 'cargo.exe'))) {
  throw "cargo tidak ditemukan di $cargoBin. Pasang Rust dulu: https://rustup.rs"
}
$env:PATH = "$cargoBin;$env:PATH"

# 1. Pastikan target gnu terpasang.
& rustup target list --installed | Where-Object { $_ -eq $target } | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'rustup gagal dijalankan.' }
if (-not (& rustup target list --installed | Where-Object { $_ -eq $target })) {
  Write-Host "Menambah target $target ..."
  & rustup target add $target
}

# 2. Cari mingw yang sudah ada (WinLibs/kandidat umum). `winget install` tanpa
#    symlink menaruhnya di folder paket, jadi folder itu ikut dicari.
$wingetPackages = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Packages'
$candidates = @(
  'C:\Program Files\WinLibs\mingw64\bin',
  'C:\Program Files (x86)\WinLibs\mingw64\bin'
) + (Get-ChildItem $wingetPackages -Directory -Filter '*WinLibs*' -ErrorAction SilentlyContinue |
  ForEach-Object { Join-Path $_.FullName 'mingw64\bin' }) +
  (Get-ChildItem 'C:\' -Directory -Filter 'mingw*' -ErrorAction SilentlyContinue |
    ForEach-Object { Join-Path $_.FullName 'bin' })

$mingwBin = $candidates | Where-Object { Test-Path (Join-Path $_ 'as.exe') } | Select-Object -First 1

# 3. Bila belum ada, pasang lewat winget (WinLibs POSIX + UCRT).
if (-not $mingwBin) {
  if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    throw 'mingw64 tidak ditemukan dan winget tidak tersedia. Pasang manual: https://winlibs.com'
  }

  Write-Host 'Memasang WinLibs (mingw64) lewat winget ...'
  & winget install --id BrechtSanders.WinLibs.POSIX.UCRT --exact --silent `
    --accept-package-agreements --accept-source-agreements
  # winget bisa mengembalikan kode "already installed"; yang penting hasil akhirnya ada.
  $mingwBin = @(
    'C:\Program Files\WinLibs\mingw64\bin'
    (Get-ChildItem 'C:\Program Files\WinLibs' -Directory -ErrorAction SilentlyContinue |
      ForEach-Object { Join-Path $_.FullName 'mingw64\bin' })
  ) | Where-Object { Test-Path (Join-Path $_ 'as.exe') } | Select-Object -First 1
}

if (-not $mingwBin) {
  throw 'mingw64 masih tidak ditemukan setelah instalasi. Buka terminal baru lalu jalankan ulang skrip ini.'
}

Write-Host "mingw64: $mingwBin"
$env:PATH = "$mingwBin;$env:PATH"

# 4. Buktikan assembler benar-benar bisa dipanggil sebelum menyalahkan Rust.
& (Join-Path $mingwBin 'as.exe') --version | Select-Object -First 1

# 5. Build + test. Test adalah gate yang selama ini tidak pernah jalan.
Write-Host "`n== cargo build --release =="
& cargo "+$toolchain" build --release --manifest-path (Join-Path $PSScriptRoot '..\rust\Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'cargo build gagal.' }

Write-Host "`n== cargo test --release =="
& cargo "+$toolchain" test --release --manifest-path (Join-Path $PSScriptRoot '..\rust\Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'cargo test gagal.' }

Write-Host "`nToolchain siap. Untuk sesi terminal baru, tambahkan ke PATH:`n  $mingwBin"
