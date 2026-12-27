# iFruit Companion 0.8.0

The direction I would prioritize is making the physical handset feel like it actually belongs to the character. When someone calls Jason, the Fold7 rings with the right caller picture. When a message arrives, it appears on the lock screen. When you get in a car, the handset offers navigation. When you open the camera, the device becomes a stabilized viewfinder.

## Implementation and validation plan

1. Preserve the renderer work and uncommitted web, gallery, motion and TLS changes in an isolated build. Check both desktop targets and Android.
2. Add opt-in system alerts and a connected-device service. Keep video idle in the background. Bind call buttons to the live session and reject stale actions. Respect private lock-screen settings.
3. Observe the game’s call, notification, audio and vehicle state. Resolve portraits and ringtone playback from the local installation only. Never package game resources. Keep existing feedback when metadata is unavailable.
4. Offer waypoint distance and bearing when driving. Stabilize the camera's gyro input while preserving deliberate turns and touch aiming.
5. Exercise focused tests, transport and desktop suites, then signed updates and repeated lock, interruption, reconnect, driving and camera checks on both phones. Record fixture coverage separately from live gameplay.

## Implementation references

[elmariolo’s Vice-Versa](https://github.com/elmariolo/vice-versa/tree/3d2d55bed22a5e07bd5eb7a9590f4ee38c927138) documents the UI provider layouts, texture formats and ringtone cue to bank mapping. See its phone_state.cpp, game_icons.cpp, text_labels.cpp and ringtone_sound.cpp, the [SixNG](https://github.com/holdmysocks/SixNG) texture notes and the VISE 1.0.2.1 text label profile. This project uses its own bounded Rust readers and the installed game files. No external media service is needed.

The Android call service uses [CallStyle](https://developer.android.com/develop/ui/views/notifications/call-style) for supported actionable calls on API 31 and up. While a call is live, the call card itself becomes the foreground service notification. A second notification with this style is rejected on tested devices. On disconnect the app invalidates the actions and releases the player. The phone requires a fresh authenticated event to ring again.

## Validation record

- **Galaxy Z Fold7 and REDMAGIC 9 Pro** ran an isolated test package with the handset service, a notification probe and a temporary paired endpoint. Both devices reported a locked keyguard, a private message, an incoming call with a large picture and an active audio player. Notification actions were invoked through their Android PendingIntents. The OS controls visibility and volume. The probe cannot confirm a person's view of a redacted screen or the speaker output.
- **PengVIn gameplay** exercised two scripted PhoneComms calls and messages. Each phone answered one call and the other ended it. The test assigned a local game portrait to the scripted contact. A live waypoint produced the same northwest arrow and 954 m distance on both phones. Leaving the vehicle cleared the prompt.
- **Stock Vodka with VISE** loaded the ASI and showed the driving prompt on both devices. One run with frame generation enabled ended with GPU device loss after portrait capture started. In a second run with frame generation disabled each handset opened, panned and stowed the camera twice. The cause of the first failure remains unresolved.
- **Controlled inputs** covered the ten local ringtone selections, portrait loading, repeated calls, obsolete actions, interrupted status updates, disconnect and reconnect. Both stationary devices produced no unintended camera movements in a five-second sample with stabilization enabled. The swipe check still moved the view. A longer handheld motion comparison remains useful.
- **Regression checks** included the desktop, relay, browser, Android JVM and emulator suites. The emulator pass preceded the last media retry and status freshness changes. The updated handset code was exercised on both physical devices. The final compatibility change uses double precision for waypoint bearing to avoid a new GLIBC dependency.
- **Remaining gameplay check** requires an unscripted incoming story call and text. Compare the actual caller, portrait, sound and message with the in-game UI while the handset is locked. A scripted contact or replay cannot validate the game's choice of contact and sound.
