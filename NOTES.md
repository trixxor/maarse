# Batch C (Android UI, channel areas)

## Done
1. Area chip in the channel header (Må:rse channels, violet for MeshCore Public/channels) + sheet "Who gets your messages?" (ui/AreasUi.kt).
   Må:rse sets via `Node.setChannelArea` (JoinChannel `name@area` / plain `name`); MeshCore via `Node.mcCall("set-scope:<conv>:<hex>")`.
2. Muted area label on received messages (BubbleMeta / McBubble). Må:rse area ID resolved with `Areas.regionId` over the six names + channel areas + node regions.
3. Filter chips only with 2+ different areas among received messages; stored per chat in Prefs.areaFilter ("-" = No area). Own messages always stay visible.
4. Chats list: " · <area>" after the name (Må:rse and MeshCore rows).
5. MeshCore Sending settings field relabelled.
6. AreasTest (reads maarse-core/tests/region_vectors.json by walking up from the working dir).
7. i18n/pending-android.json (also has "Use", not in the plan table).
- Msg got `region` (DB column added in Db.onOpen); channel names with `@area` are shown without the area (Node.convTitle).

## Left / not checked
- Phone check not done: adb showed no attached device (2026-12-07). Check chip, sheet, labels, filter in dark/light and font 1.3 once a phone is attached.

## Rerun
cd android && ./gradlew assembleDebug testDebugUnitTest --tests '*AreasTest'
