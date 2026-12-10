# Fast update over GFSK: UI notes (guided flow)

## Done
- Web (index.html, `fwFlowBuild`) and Android (ui/FirmwareScreen.kt, Firmware.kt): the old form is replaced by
  the guided flow (two choices; which / check / ready / progress / result; trial screen; collapsed Advanced).
- No radio-type choice: the board comes from the repeater's second reply (`OtaInfo`). A repeater that does not
  send it gets "update it once with a cable".
- Host: the job's `reason` is now set for ordinary updates too. 17 fwupdate tests pass.
- da.json updated, i18n_check clean; GUIDE section rewritten.

## Seen
- Web, headless Edge, 390 px, Danish, host and radios simulated in the page: all steps, no JS errors.
- Phone (APK installed 2026-12-10): home, Advanced, repeater list, and the check problems "does not answer" /
  "connect your own radio" (its saved Bluetooth radio was out of reach and reconnecting every 8 s).

## Not tested
- A real update or a real repeater answer from either screen; Android ready/progress/result/trial screens.
