; Bethesda Strings Editor — Windows installer (NSIS).
;
; Mirrors gui/file_associations.py's registry plan: one ProgID per MIME type,
; OpenWithProgids always, the extension default only behind /SETDEFAULT so a
; user-chosen .esp handler in a modding tool is never silently stolen.
; HKCU-only (per-user install, no admin), like the Python plan.

!define APPNAME "Bethesda Strings Editor"
!define COMPANY "Bethesda Strings Editor contributors"
!define PROGID_STRINGS "BethesdaStringsEditor.Strings"
!define PROGID_PLUGIN  "BethesdaStringsEditor.Plugin"
!define PROGID_ARCHIVE "BethesdaStringsEditor.Archive"
!include "LogicLib.nsh"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\BethesdaStringsEditor"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
; Where the Windows build lives — cross-compiles to target/x86_64-pc-windows-gnu,
; native MSVC runners use target/release. Override with /DBINDIR=...
!ifndef BINDIR
  !define BINDIR "..\..\target\x86_64-pc-windows-gnu\release"
!endif

Name "${APPNAME} ${VERSION}"
OutFile "..\..\target\package\bethesda-strings-editor-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Bethesda Strings Editor"
RequestExecutionLevel user

!ifndef VINUM
  !define VINUM "0.0.0.0"
!endif
VIProductVersion "${VINUM}"
VIAddVersionKey "ProductName" "${APPNAME}"
VIAddVersionKey "CompanyName" "${COMPANY}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"
VIAddVersionKey "FileDescription" "Translate Bethesda localisation files"

Page directory
Page components
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
Page instfiles

Section "Editor (required)"
    SectionIn RO
    SetOutPath "$INSTDIR"
    File "${BINDIR}\bs-gui.exe"
    File "..\..\..\README.md"
    File "..\..\..\LICENSE"
    ; width_fit/font_checker resolve bundled faces from data/fonts beside the exe
    SetOutPath "$INSTDIR\data\fonts"
    File "..\..\..\data\fonts\NB_Architekt.ttf"
    File "..\..\..\data\fonts\NB_Architekt_Light.ttf"
    File "..\..\..\data\fonts\RF_35_M.ttf"
    File "..\..\..\data\fonts\RF_55_M.ttf"
    File "..\..\..\data\fonts\RF_55_SB.ttf"

    ; ProgIDs — one per MIME type, same table as EXTENSION_TYPES/PROG_IDS
    WriteRegStr HKCU "Software\Classes\${PROGID_STRINGS}\DefaultIcon" "" "$INSTDIR\bs-gui.exe,1"
    WriteRegStr HKCU "Software\Classes\${PROGID_STRINGS}\shell\open\command" "" '"$INSTDIR\bs-gui.exe" "%1"'
    ; Register every extension as an "Open with" candidate. Never claim the
    ; default handler here: Windows protects UserChoice, and stealing .esp from
    ; a modding tool the user picked is worse than an extra click.
    WriteRegStr HKCU "Software\Classes\.strings\OpenWithProgids" "${PROGID_STRINGS}" ""
    WriteRegStr HKCU "Software\Classes\.dlstrings\OpenWithProgids" "${PROGID_STRINGS}" ""
    WriteRegStr HKCU "Software\Classes\.ilstrings\OpenWithProgids" "${PROGID_STRINGS}" ""

    WriteRegStr HKCU "Software\Classes\${PROGID_PLUGIN}\DefaultIcon" "" "$INSTDIR\bs-gui.exe,1"
    WriteRegStr HKCU "Software\Classes\${PROGID_PLUGIN}\shell\open\command" "" '"$INSTDIR\bs-gui.exe" "%1"'
    WriteRegStr HKCU "Software\Classes\.esp\OpenWithProgids" "${PROGID_PLUGIN}" ""
    WriteRegStr HKCU "Software\Classes\.esm\OpenWithProgids" "${PROGID_PLUGIN}" ""
    WriteRegStr HKCU "Software\Classes\.esl\OpenWithProgids" "${PROGID_PLUGIN}" ""

    WriteRegStr HKCU "Software\Classes\${PROGID_ARCHIVE}\DefaultIcon" "" "$INSTDIR\bs-gui.exe,1"
    WriteRegStr HKCU "Software\Classes\${PROGID_ARCHIVE}\shell\open\command" "" '"$INSTDIR\bs-gui.exe" "%1"'
    WriteRegStr HKCU "Software\Classes\.ba2\OpenWithProgids" "${PROGID_ARCHIVE}" ""

    ; uninstall metadata
    WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${APPNAME}"
    WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${COMPANY}"
    WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\bs-gui.exe"
    WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
    WriteUninstaller "$INSTDIR\uninstall.exe"
SectionEnd

Section /o "Set as default handler" SETDEFAULT
    ; Only when the user asks: claim the extension default (never silently).
    WriteRegStr HKCU "Software\Classes\.strings" "" "${PROGID_STRINGS}"
    WriteRegStr HKCU "Software\Classes\.dlstrings" "" "${PROGID_STRINGS}"
    WriteRegStr HKCU "Software\Classes\.ilstrings" "" "${PROGID_STRINGS}"
    WriteRegStr HKCU "Software\Classes\.esp" "" "${PROGID_PLUGIN}"
    WriteRegStr HKCU "Software\Classes\.esm" "" "${PROGID_PLUGIN}"
    WriteRegStr HKCU "Software\Classes\.esl" "" "${PROGID_PLUGIN}"
    WriteRegStr HKCU "Software\Classes\.ba2" "" "${PROGID_ARCHIVE}"
SectionEnd

Section "Start Menu shortcut"
    CreateDirectory "$SMPROGRAMS\${APPNAME}"
    CreateShortcut "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk" "$INSTDIR\bs-gui.exe"
    CreateShortcut "$SMPROGRAMS\${APPNAME}\Uninstall.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "Uninstall"
    Delete "$INSTDIR\bs-gui.exe"
    Delete "$INSTDIR\data\fonts\*.ttf"
    RMDir "$INSTDIR\data\fonts"
    RMDir "$INSTDIR\data"
    Delete "$INSTDIR\README.md"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    RMDir "$SMPROGRAMS\${APPNAME}"

    ; Remove our OpenWithProgids values, then the keys if nothing else uses
    ; them. The optional "Set as default" component is cleaned below.
    DeleteRegValue HKCU "Software\Classes\.strings\OpenWithProgids" "${PROGID_STRINGS}"
    DeleteRegValue HKCU "Software\Classes\.dlstrings\OpenWithProgids" "${PROGID_STRINGS}"
    DeleteRegValue HKCU "Software\Classes\.ilstrings\OpenWithProgids" "${PROGID_STRINGS}"
    DeleteRegValue HKCU "Software\Classes\.esp\OpenWithProgids" "${PROGID_PLUGIN}"
    DeleteRegValue HKCU "Software\Classes\.esm\OpenWithProgids" "${PROGID_PLUGIN}"
    DeleteRegValue HKCU "Software\Classes\.esl\OpenWithProgids" "${PROGID_PLUGIN}"
    DeleteRegValue HKCU "Software\Classes\.ba2\OpenWithProgids" "${PROGID_ARCHIVE}"
    DeleteRegKey /ifempty HKCU "Software\Classes\.strings\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\.dlstrings\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\.ilstrings\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\.esp\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\.esm\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\.esl\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\.ba2\OpenWithProgids"
    ReadRegStr $0 HKCU "Software\Classes\.strings" ""
    ${If} $0 == "${PROGID_STRINGS}"
        DeleteRegValue HKCU "Software\Classes\.strings" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\.dlstrings" ""
    ${If} $0 == "${PROGID_STRINGS}"
        DeleteRegValue HKCU "Software\Classes\.dlstrings" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\.ilstrings" ""
    ${If} $0 == "${PROGID_STRINGS}"
        DeleteRegValue HKCU "Software\Classes\.ilstrings" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\.esp" ""
    ${If} $0 == "${PROGID_PLUGIN}"
        DeleteRegValue HKCU "Software\Classes\.esp" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\.esm" ""
    ${If} $0 == "${PROGID_PLUGIN}"
        DeleteRegValue HKCU "Software\Classes\.esm" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\.esl" ""
    ${If} $0 == "${PROGID_PLUGIN}"
        DeleteRegValue HKCU "Software\Classes\.esl" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\.ba2" ""
    ${If} $0 == "${PROGID_ARCHIVE}"
        DeleteRegValue HKCU "Software\Classes\.ba2" ""
    ${EndIf}
    DeleteRegKey /ifempty HKCU "Software\Classes\.strings"
    DeleteRegKey /ifempty HKCU "Software\Classes\.dlstrings"
    DeleteRegKey /ifempty HKCU "Software\Classes\.ilstrings"
    DeleteRegKey /ifempty HKCU "Software\Classes\.esp"
    DeleteRegKey /ifempty HKCU "Software\Classes\.esm"
    DeleteRegKey /ifempty HKCU "Software\Classes\.esl"
    DeleteRegKey /ifempty HKCU "Software\Classes\.ba2"
    DeleteRegKey HKCU "Software\Classes\${PROGID_STRINGS}"
    DeleteRegKey HKCU "Software\Classes\${PROGID_PLUGIN}"
    DeleteRegKey HKCU "Software\Classes\${PROGID_ARCHIVE}"
    DeleteRegKey HKCU "${UNINSTKEY}"
SectionEnd
