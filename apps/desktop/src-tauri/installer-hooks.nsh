; Cortex installer hooks (WIT-48): the "Local Whisper" option.
;
; Tauri includes this file before it declares its pages, so the two page
; functions defined below attach to its first page, the Welcome page: the
; option shows there, ticked, before anything is installed. Passive and silent
; installs skip that page and keep the default, which is to install it.
;
; The option downloads nothing into the installer itself: after the app is in
; place, the installed exe fetches and checks Whisper with the same code the
; app's "Install local Whisper" uses (`--install-whisper`). A failed download
; does not fail the install; the app falls back to Windows speech recognition
; and offers the install again.

!include nsDialogs.nsh

Var CortexWhisperCheckbox
; "1" once the person unticks the option; empty means install.
Var CortexSkipWhisper

!define MUI_PAGE_CUSTOMFUNCTION_SHOW CortexWhisperShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CortexWhisperLeave

Function CortexWhisperShow
  ${NSD_CreateCheckbox} 120u 150u 195u 24u "Install local Whisper for voice dictation (downloads about 200 MB; speech stays on this computer)"
  Pop $CortexWhisperCheckbox
  SetCtlColors $CortexWhisperCheckbox "" "FFFFFF"
  ${If} $CortexSkipWhisper != "1"
    ${NSD_Check} $CortexWhisperCheckbox
  ${EndIf}
FunctionEnd

Function CortexWhisperLeave
  ${NSD_GetState} $CortexWhisperCheckbox $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $CortexSkipWhisper ""
  ${Else}
    StrCpy $CortexSkipWhisper "1"
  ${EndIf}
FunctionEnd

!macro NSIS_HOOK_POSTINSTALL
  ${If} $CortexSkipWhisper != "1"
    DetailPrint "Installing local Whisper (downloads about 200 MB)..."
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --install-whisper' $0
    ${If} $0 != 0
      DetailPrint "Local Whisper was not installed. Cortex can install it later from Chats."
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; While the exe is still there: Claude Code and Antigravity get back the
  ; status lines they had before Cortex attached its usage bridge (QA B-01).
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --release-status-lines' $0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; The component goes with the app; the data directory beside it stays.
  RMDir /r "$LOCALAPPDATA\Cortex\whisper"
!macroend
