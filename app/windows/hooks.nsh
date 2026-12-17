; What the installer adds to Tauri's, and the uninstaller takes away.
;
; Rung offers itself for the program files it reads and takes none of them.
; It is registered as an application that supports these types
; (Software\Classes\Applications\<program>\SupportedTypes), which lists it
; under "Open with". Nothing is written under Software\Classes\.<type>:
; that key says which program a double-click starts, and a key written
; there for one user stands in front of the one the vendor's software
; wrote for the computer. So a type the vendor's software opens stays the
; vendor's, whichever of the two is installed first, and for a type nothing
; opens Windows asks the person, with Rung in its list.
;
; The types are the ones in rung_formats::OFFERED_EXTENSIONS; a test holds
; the two lists together. Tauri's own bundle.fileAssociations is not used
; on Windows: its installer makes the app the default for each type.

!define RUNG_APPLICATION_KEY "Software\Classes\Applications\${MAINBINARYNAME}.exe"

!macro RUNG_SUPPORTS EXT
  WriteRegStr SHCTX "${RUNG_APPLICATION_KEY}\SupportedTypes" ".${EXT}" ""
!macroend

; Tells the shell that what opens a file may have changed.
!macro RUNG_TYPES_CHANGED
  System::Call "shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; An older version may have listed a type this one does not.
  DeleteRegKey SHCTX "${RUNG_APPLICATION_KEY}"
  WriteRegStr SHCTX "${RUNG_APPLICATION_KEY}" "FriendlyAppName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "${RUNG_APPLICATION_KEY}\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  !insertmacro RUNG_SUPPORTS "acd"
  !insertmacro RUNG_SUPPORTS "l5x"
  !insertmacro RUNG_SUPPORTS "ap13"
  !insertmacro RUNG_SUPPORTS "ap14"
  !insertmacro RUNG_SUPPORTS "ap15"
  !insertmacro RUNG_SUPPORTS "ap16"
  !insertmacro RUNG_SUPPORTS "ap17"
  !insertmacro RUNG_SUPPORTS "ap18"
  !insertmacro RUNG_SUPPORTS "ap19"
  !insertmacro RUNG_SUPPORTS "ap20"
  !insertmacro RUNG_SUPPORTS "ap21"
  !insertmacro RUNG_SUPPORTS "ap15_1"
  !insertmacro RUNG_SUPPORTS "zap13"
  !insertmacro RUNG_SUPPORTS "zap14"
  !insertmacro RUNG_SUPPORTS "zap15"
  !insertmacro RUNG_SUPPORTS "zap16"
  !insertmacro RUNG_SUPPORTS "zap17"
  !insertmacro RUNG_SUPPORTS "zap18"
  !insertmacro RUNG_SUPPORTS "zap19"
  !insertmacro RUNG_SUPPORTS "zap20"
  !insertmacro RUNG_SUPPORTS "zap21"
  !insertmacro RUNG_SUPPORTS "zap15_1"
  !insertmacro RUNG_SUPPORTS "tsproj"
  !insertmacro RUNG_SUPPORTS "plcproj"
  !insertmacro RUNG_SUPPORTS "tnzip"
  !insertmacro RUNG_SUPPORTS "tszip"
  !insertmacro RUNG_SUPPORTS "tpzip"
  !insertmacro RUNG_SUPPORTS "tcpou"
  !insertmacro RUNG_SUPPORTS "tcdut"
  !insertmacro RUNG_SUPPORTS "tcgvl"
  !insertmacro RUNG_SUPPORTS "tcio"
  !insertmacro RUNG_SUPPORTS "tctto"
  !insertmacro RUNG_SUPPORTS "project"
  !insertmacro RUNG_SUPPORTS "projectarchive"
  !insertmacro RUNG_TYPES_CHANGED
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey SHCTX "${RUNG_APPLICATION_KEY}"
  !insertmacro RUNG_TYPES_CHANGED
!macroend
