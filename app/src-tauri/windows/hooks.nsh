; SPDX-License-Identifier: GPL-3.0-or-later
; SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
;
; Sommerfeld installs per user under %LOCALAPPDATA%\Programs\Sommerfeld
; (spec section 9.8), like other per-user apps, instead of Tauri's default
; %LOCALAPPDATA%\Sommerfeld. A folder the user picked is kept.
;
; Tauri's template runs `SetOutPath $INSTDIR` just before this hook, so the
; output path must be set again for the files to follow the new folder.

!macro NSIS_HOOK_PREINSTALL
  StrCmp $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}" 0 +3
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"
    SetOutPath $INSTDIR
!macroend
