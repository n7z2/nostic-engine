@echo off
rem Build and run natively on Windows (real GPU). From WSL use ./run.sh.
rem   run                  editor with the test level (extra arguments are passed on)
rem   run game             the test level as a standalone game
rem   run engine           the engine's own editor with no game, on crates\editor\assets
rem   run test             unit tests
rem The editor and the game are the game's own, the engine's with its Rust code in
rem them (GAME_EDITOR and GAME_PROGRAM, bins in its Cargo.toml), opening the project
rem in the folder GAME names; its C++ is built first. "run engine" is the engine's
rem own editor, for a game without Rust code. (--bin without -p, so cargo builds
rem the same libraries for each as for the tests.)
rem The editor can play in the game's program too (In Its Own Program), so that's
rem built with it.
rem It ends with cargo's exit code: at "end", as a bare "exit /b" in a block or
rem after || gives 0 when started with "cmd /c" (as run.sh does).
setlocal
cd /d "%~dp0"
set "GAME=test_level"
set "GAME_EDITOR=apartment_editor"
set "GAME_PROGRAM=apartment"
set "CARGO=%USERPROFILE%\.cargo\bin\cargo.exe"
if not exist "%CARGO%" set "CARGO=cargo"

if /i "%~1"=="engine" (
    "%CARGO%" run --bin editor -- %2 %3 %4 %5 %6 %7 %8 %9
    goto end
)
if /i "%~1"=="test" (
    "%CARGO%" test --workspace --lib --bins --tests
    goto end
)
set "BINS=--bin %GAME_EDITOR% --bin %GAME_PROGRAM%"
if /i "%~1"=="game" set "BINS=--bin %GAME_PROGRAM%"
"%CARGO%" build %BINS% --bin nos_header_tool --bin nos_build_tool || goto end
"%CARGO%" run -q --bin nos_build_tool -- "%GAME%" || goto end
if /i "%~1"=="game" (
    "%CARGO%" run --bin %GAME_PROGRAM% -- --project "%GAME%" %2 %3 %4 %5 %6 %7 %8 %9
) else (
    "%CARGO%" run --bin %GAME_EDITOR% -- --project "%GAME%" %*
)
:end
exit /b %ERRORLEVEL%
