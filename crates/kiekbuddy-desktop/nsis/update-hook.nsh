; Kiekbuddy NSIS hook: make in-app updates reliable on Windows.
;
; Tauri's updater launches this installer from inside the running app and then
; exits immediately. Tauri's NSIS template checks whether the app is still
; running via the Windows Restart Manager (CheckIfAppIsRunning). If the old
; process is still on its way out, that check can fail ("Failed to kill
; Kiekbuddy") and abort the whole update, leaving the app closed and not
; updated (see tauri-apps/tauri#16277).
;
; In /UPDATE mode we therefore wait (up to 20 s, polling every 250 ms) until
; nothing has the app executable open before the template's check runs.

Var UpdateWaitSession
Var UpdateWaitTries
Var UpdateWaitRet

!macro NSIS_HOOK_PREINSTALL
  ${If} $UpdateMode = 1
    StrCpy $UpdateWaitTries 0
    update_wait_loop:
      StrCpy $UpdateWaitRet 0
      !insertmacro RestartManager_StartSession $UpdateWaitSession
      ${If} $UpdateWaitSession != ""
        !insertmacro RestartManager_RegisterFile $UpdateWaitSession "$INSTDIR\${MAINBINARYNAME}.exe"
        ${If} $0 = 0
          System::Call 'RSTRTMGR::RmGetList(p $UpdateWaitSession, *i .r1, *i .r2, p 0, *i .r3) i .r0'
          StrCpy $UpdateWaitRet $0
        ${EndIf}
        !insertmacro RestartManager_EndSession $UpdateWaitSession
      ${EndIf}
      ${If} $UpdateWaitRet = 0
        Goto update_wait_done
      ${EndIf}
      IntOp $UpdateWaitTries $UpdateWaitTries + 1
      ${If} $UpdateWaitTries >= 80
        Goto update_wait_done
      ${EndIf}
      Sleep 250
      Goto update_wait_loop
    update_wait_done:
  ${EndIf}
!macroend
