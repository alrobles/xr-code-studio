# Estrategia de Instalador Windows y Adopción Científica en Latinoamérica (`xr-code-studio` + `xr`)

Resultado consolidado de las **3 rondas de debate multiagente (`DiDAL`, 9 asientos)** (`f44c6fc631a2`, `f83c45874aaf`, `838e34984cc5`).

---

## 1. Diagnóstico de Factibilidad Windows para `xr-code-studio` (`xrcs`)

- **Ventaja estructural (`ADR-003` + Web UI local):** Tanto `xrcs.exe` como `xr.exe` tienen **0% dependencia de `R.dll`**, y la interfaz de `xr-code-studio` corre sobre `Axum` en `127.0.0.1` usando `msedge.exe --app` (Edge viene preinstalado en Windows 10/11) con fallback automático a Chrome/Firefox/`cmd /C start`.
- **Bloqueadores resueltos en Fase 1:**
  1. Descubrimiento automático de `Rscript.exe` sin exigir `R` en `PATH` (`crates/xr-worker/src/r_locator.rs`: `XR_RSCRIPT` -> `PATH` -> Registro `HKCU/HKLM\Software\R-core\R` -> `%ProgramFiles%\R` / `%LOCALAPPDATA%\Programs\R` ordenado por semver).
  2. Whitelist de entorno Windows tras `Command::env_clear()` (`SystemRoot`, `WINDIR`, `USERPROFILE`, `LOCALAPPDATA`, `APPDATA`, `TEMP`, `TMP`, `COMSPEC`, `SYSTEMDRIVE`) para no romper UCRT/WinSock.
  3. Terminación de árbol de procesos en Windows (`taskkill /PID <pid> /T /F` en `WorkerControlHandle`).
  4. Limpieza del prefijo verbatim `\\?\` y conversión `\` -> `/` antes de `.libPaths(...)` (`strip_windows_verbatim_prefix`).
  5. Perfil de navegador en `%LOCALAPPDATA%\xrcs\profiles` (fuera de `project_root` para evitar errores en OneDrive, USB exFAT y `MAX_PATH`).
  6. Pruebas unitarias explícitas con rutas UTF-8 y tildes en español (`Usuarios\María José\...`).

---

## 2. Los 5 Pilares para Adopción en la Comunidad Científica de Latinoamérica

1. **Instalador Per-User Cero-Administrador (`PrivilegesRequired=lowest`):**
   - Implementado en `packaging/windows/xrcs-installer.iss` (Inno Setup 6). Instala en `%LOCALAPPDATA%\Programs\xr-code-studio`, registra `.xr` y `.xrproj` en `HKCU\Software\Classes` y actualiza el `PATH` del usuario sin pedir contraseña de administrador (vital en salas de cómputo universitarias).
2. **Inglés por Defecto con Español Seleccionable (`EN` default / `ES` opcional) + Diagnóstico Claro de R:**
   - Tanto el instalador Inno Setup (`LanguageDetectionMethod=none`, `ShowLanguageDialog=yes`, `english` primero y `spanish` seleccionable) como la interfaz web de `xr-code-studio` (`<html lang="en">` y selector `EN`/`ES`) inician en inglés por defecto y permiten cambiar a español con un clic. Si el usuario aún no tiene R instalado, informa con claridad dónde obtener CRAN R sin bloquear la apertura en modo estático.
3. **Cero Compiladores (`Rtools44` / `rustc`) para el Usuario Final:**
   - Gracias a los endpoints `/bin/windows/contrib/{r_minor}/PACKAGES[.gz]` y `.zip` añadidos en `XRAN`, los estudiantes e investigadores descargan binarios Windows precompilados en segundos.
4. **Distribución Portable `.zip` + Modo Aula / USB Offline:**
   - `packaging/windows/package-windows.ps1` genera tanto el instalador `.exe` como un `.zip` portable con `SHA256SUMS-windows.txt` para aulas con conectividad limitada o políticas restrictivas.
5. **Confiabilidad y Firma (`Authenticode` + `Ed25519`):**
   - Hoja de ruta clara para firmar ejecutables e instalador con Authenticode (evitando alertas de Windows SmartScreen en beta pública) antes de sellar el manifiesto Ed25519 de `XRAN` y publicar el manifiesto `winget`.

---

## 3. Cómo Construir el Instalador en Windows (`windows-latest`)

- **Automatizado en CI:** `.github/workflows/release.yml` compila `xr.exe` y `xrcs.exe`, ejecuta `cargo test --workspace`, verifica `0% R.dll` (`ADR-003`), ejecuta el smoke test silencioso del instalador, y genera `xrcs-v0.1.0-x86_64-pc-windows-msvc.zip` + `xrcs-setup-v0.1.0-x64.exe`.
- **Local en Windows (PowerShell):**
  ```powershell
  .\packaging\windows\package-windows.ps1 -XrRepo ..\xr-devel
  ```
