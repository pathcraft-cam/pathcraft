; The PathCraft setup for Windows (M5.29): per user, without administrator rights (owner,
; 2026-11-03), with Start menu and uninstall entries and pathcraft-cli on the PATH as an option.
;
; cargo-packager renders this template (Handlebars: the values in double braces) and runs makensis on it;
; `cargo xtask package --format nsis` stages it. Written for PathCraft from the NSIS 3 Users
; Manual (Modern UI 2, sections, registry and uninstaller instructions, StrFunc.nsh). It loads no
; plugin DLL, and zlib is the only compressor, so the setup carries NSIS's zlib-licensed parts
; only (ATTRIBUTION.md, "Build tools"). No file type is registered: Windows takes `.json` as the
; extension of `*.pcjob.json`, and `.json` is not PathCraft's to take.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID zlib
!if "{{arch}}" == "x64"
  Target amd64-unicode
!endif

!include LogicLib.nsh
!include MUI2.nsh
!include StrFunc.nsh
!include WinMessages.nsh
${StrStr}
${UnStrRep}

!define PRODUCTNAME "{{product_name}}"
!define VERSION "{{version}}"
!define MANUFACTURER "{{manufacturer}}"
!define IDENTIFIER "{{identifier}}"
!define MAINBINARY "{{main_binary_name}}.exe"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${IDENTIFIER}"

Name "${PRODUCTNAME}"
BrandingText "${PRODUCTNAME} ${VERSION}"
OutFile "{{out_file}}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCTNAME}"
InstallDirRegKey HKCU "${UNINSTKEY}" "InstallLocation"
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "{{version_with_build}}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "CompanyName" "${MANUFACTURER}"
VIAddVersionKey "FileDescription" "{{short_description}}"
VIAddVersionKey "LegalCopyright" "{{copyright}}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!define MUI_ICON "{{installer_icon}}"
!define MUI_UNICON "{{installer_icon}}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${MAINBINARY}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "PathCraft" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "/oname={{main_binary_name}}.exe" "{{main_binary_path}}"
  {{#each binaries}}
  File "/oname={{this}}" "{{@key}}"
  {{/each}}
  {{#each resources_dirs}}
  CreateDirectory "$INSTDIR\\{{this}}"
  {{/each}}
  {{#each resources}}
  File "/oname={{this}}" "{{@key}}"
  {{/each}}
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\${MAINBINARY}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" {{estimated_size}}
SectionEnd

Section "Start menu entry" SecStartMenu
  CreateShortCut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARY}"
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortCut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARY}"
SectionEnd

; Appends $INSTDIR to the user's PATH (HKCU\Environment), once, and records that it did, so the
; uninstaller takes out only what the setup put in. A PATH NSIS cannot read whole (longer than
; its string limit) is left alone and said: writing back a cut value would lose entries.
Section /o "pathcraft-cli on the PATH" SecPath
  StrCpy $1 0
  StrCpy $2 ""
  ${Do}
    EnumRegValue $3 HKCU "Environment" $1
    ${If} $3 == ""
      ${ExitDo}
    ${EndIf}
    ${If} $3 == "Path"
      StrCpy $2 "found"
      ${ExitDo}
    ${EndIf}
    IntOp $1 $1 + 1
  ${Loop}
  ClearErrors
  ReadRegStr $0 HKCU "Environment" "Path"
  ${If} ${Errors}
  ${AndIf} $2 == "found"
    MessageBox MB_OK|MB_ICONEXCLAMATION "Your PATH is too long for this setup to change safely. To run pathcraft-cli from any directory, add $INSTDIR to it yourself." /SD IDOK
    DetailPrint "PATH not changed: it could not be read whole"
    Return
  ${EndIf}
  ${StrStr} $1 ";$0;" ";$INSTDIR;"
  ${If} $1 != ""
    DetailPrint "PATH already holds $INSTDIR"
    Return
  ${EndIf}
  ${If} $0 == ""
    StrCpy $0 "$INSTDIR"
  ${Else}
    StrCpy $1 $0 1 -1
    ${If} $1 == ";"
      StrCpy $0 $0 -1
    ${EndIf}
    StrCpy $0 "$0;$INSTDIR"
  ${EndIf}
  StrLen $1 $0
  ${If} $1 >= ${NSIS_MAX_STRLEN}
    MessageBox MB_OK|MB_ICONEXCLAMATION "Your PATH would become too long for this setup to write safely. To run pathcraft-cli from any directory, add $INSTDIR to it yourself." /SD IDOK
    DetailPrint "PATH not changed: too long"
    Return
  ${EndIf}
  WriteRegExpandStr HKCU "Environment" "Path" "$0"
  WriteRegDWORD HKCU "${UNINSTKEY}" "PathAdded" 1
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
  DetailPrint "Added $INSTDIR to the PATH"
SectionEnd

LangString DESC_SecMain ${LANG_ENGLISH} "The desktop app and pathcraft-cli (the command line and MCP server), with their licence texts."
LangString DESC_SecStartMenu ${LANG_ENGLISH} "A Start menu entry for PathCraft."
LangString DESC_SecDesktop ${LANG_ENGLISH} "A PathCraft shortcut on the desktop."
LangString DESC_SecPath ${LANG_ENGLISH} "Adds the installation folder to your PATH, so pathcraft-cli runs from any directory."
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_SecMain)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartMenu} $(DESC_SecStartMenu)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_SecDesktop)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPath} $(DESC_SecPath)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; Removes what the setup installed: the files by name (never the folder's other contents), the
; entries, and the PATH entry when the setup added it. The configuration directory (%APPDATA%\
; pathcraft) stays.
Section "Uninstall"
  ReadRegDWORD $1 HKCU "${UNINSTKEY}" "PathAdded"
  ${If} $1 == 1
    ClearErrors
    ReadRegStr $0 HKCU "Environment" "Path"
    ${If} ${Errors}
      DetailPrint "PATH not changed: it could not be read whole; remove $INSTDIR from it yourself"
    ${Else}
      ${UnStrRep} $0 ";$0;" ";$INSTDIR;" ";"
      StrCpy $0 $0 "" 1
      StrCpy $1 $0 1 -1
      ${If} $1 == ";"
        StrCpy $0 $0 -1
      ${EndIf}
      ${If} $0 == ""
        DeleteRegValue HKCU "Environment" "Path"
      ${Else}
        WriteRegExpandStr HKCU "Environment" "Path" "$0"
      ${EndIf}
      SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
    ${EndIf}
  ${EndIf}
  Delete "$INSTDIR\${MAINBINARY}"
  {{#each binaries}}
  Delete "$INSTDIR\\{{this}}"
  {{/each}}
  {{#each resources}}
  Delete "$INSTDIR\\{{this}}"
  {{/each}}
  ; Twice: a folder goes once the folders in it are gone (they come after it in name order).
  {{#each resources_dirs}}
  RMDir "$INSTDIR\\{{this}}"
  {{/each}}
  {{#each resources_dirs}}
  RMDir "$INSTDIR\\{{this}}"
  {{/each}}
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  Delete "$DESKTOP\${PRODUCTNAME}.lnk"
  DeleteRegKey HKCU "${UNINSTKEY}"
SectionEnd
