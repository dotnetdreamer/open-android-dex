# LinuxOnDroid distribution checks

Tested on 12 December 2026 with a separate debug package. Each phone installed
one distribution at a time. Tests used Git as the optional application, except
for Ubuntu on the N55, which used the full default selection. These results
cover development builds throughout the work. The Samsung and Redmi received
viewer updates during the Void checks.

| Guest | Galaxy A13, Android 12, ARMv7 | Redmi 9A, Android 11, ARMv7 | N55, Android 16, ARM64 |
| --- | --- | --- | --- |
| Ubuntu 24.04 | Passed | Passed | Desktop passed, cold launches observed |
| Debian 13 | Passed | Passed | Untested |
| Debian 12 | Passed | Passed | Passed |
| Alpine 3.23.8 | Passed | Passed | Untested |
| Void Linux | Passed | Passed | Untested |

A pass includes installing through the chooser, identifying the guest,
opening XFCE through the viewer, checking Git, the X display and the PulseAudio
sink, then stopping the app and repeating the checks after reopening it.
The ARMv7 checks also covered the SSH and SFTP executables, hard-link counts
and a clean dpkg audit on apt guests. See the [phone test instructions](../openandroiddex-linux/README.md#testing-a-phone-install).

On the N55 the Ubuntu install included Firefox, Chromium, VS Code and Git.
The first restart probe stopped before XFCE started. Subsequent cold launches
showed a connected viewer and XFCE processes. Testing stopped before the
full restart probe could be repeated. No numbers from that phone were used
for the performance comparison.

## Additional checks

- The Samsung installed GIMP through Add apps on Alpine without a desktop
  restart. Git still worked, GIMP reported version 3.0.4 and its XFCE menu
  entry used `oadx-run`. The 32-bit Node.js executable crashed on startup,
  so this application is omitted on ARMv7.
- Removing Alpine from the Samsung through Uninstall Linux returned to the
  initial installation flow. The chooser then installed Void. A terminal
  launched through `oadx-run` ran Git. Opening the home screen and returning
  kept the same runtime process.
- Alpine 3.24 failed to render icons under PRoot. The 3.23.8 image uses the
  compatible graphics loaders. On the Redmi, Android reclaimed the Linux
  service during startup in early builds. The visible viewer now
  [binds to the active service](https://developer.android.com/develop/background-work/services/bound-services)
  and releases that connection when hidden.
- On the Redmi, an isolated build intentionally terminated the Void
  [WebView renderer](https://developer.android.com/reference/android/webkit/WebViewRenderProcess#terminate())
  after the first frame. The replacement viewer connected
  3.65 seconds after termination. The Android service PID and Linux runtime
  PID stayed unchanged, and the desktop checks passed again. The test
  trigger was removed before building the deliverable.
- Full browser sessions, remote connections, GPU acceleration and a physical
  x86-64 device were outside this test matrix.

## Ubuntu performance on the Galaxy A13

| Measurement | Original median | Updated median |
| --- | ---: | ---: |
| Clean package repair versus clean-state check, 3 runs | 3,743 ms | 156 ms |
| Fetching 31 viewer modules over 6 local HTTP connections, 7 runs | 384 ms | 249 ms |
| Runtime start to a connected viewer, 5 cold launches | 4,512 ms | 4,562 ms |
| Runtime start to XFCE desktop, panel and window manager processes, 5 cold launches | 7,361 ms | 7,361 ms |

The file test verified identical bytes. Both the HTTP and launch comparisons
excluded one warm-up. The transfer improvement did not produce a
measurable improvement in overall desktop startup. Resolution and image
quality stayed unchanged. Ubuntu and Debian can skip two redundant repair
passes on a clean first install. Retries still use the full repair path.
