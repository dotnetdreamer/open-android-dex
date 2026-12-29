# Open Android DeX privacy policy

Effective 26 December 2026

Open Android DeX shows your Android phone's desktop and apps on your Windows, Mac or Linux computer. This page explains what the Open Android DeX app for computers does with your data. The short version: Open Android DeX collects nothing about you, and everything you do stays between your phone and your computer unless you send something somewhere yourself.

For the LinuxOnDroid app on Google Play, see [the LinuxOnDroid privacy policy](linuxondroid-privacy.md).

## What we collect

Nothing. Open Android DeX has:

- No account and no sign-in
- No ads
- No analytics, tracking or crash reporting
- No server of our own that the app talks to

We never see your screen, your files, your messages, what you type or how you use the app.

## Between your phone and your computer

Everything the desktop shows travels only between your phone and your computer: over the USB cable, or straight across your own Wi-Fi network when you work without the cable.

- **The screen, the sound, your clicks and your typing** go to the phone and back to your computer, and nowhere else
- **Copy and paste** moves the text or picture you copied between your phone and your computer
- **Files you drag onto the phone, and what you send from the phone's share menu,** go only to the other device
- **Your phone's notifications** show as Windows notifications on your computer, with a reply box when the phone offers one. A reply you type goes to your phone. Open Android DeX takes the notifications out of Windows' notification center when the app closes
- **The Photos tab** shows the newest photos on your phone. Photos are saved on your computer only if you turn on saving photos
- **Calls** ring on your computer only while Open Android DeX runs, with Answer and Decline buttons that act on your phone
- **Text messages in Linux** stay on your phone. After you click **Turn on**, a program in your phone's own Linux shows your text messages and sends the text messages you write. Your computer shows the picture of Messages, and keeps no text message, no name and no phone number

Nothing in this list is recorded by us or sent to us.

## What stays on your computer

Open Android DeX keeps settings, the names of the phones you connected, app icons and a log of what the app did in the app's own folders on your computer. The log helps when something goes wrong and never leaves your computer unless you send the log to someone yourself.

- Uninstalling Open Android DeX from the Microsoft Store removes the app and the app's folders
- The version from GitHub keeps the app's folders under your user folder's AppData, where you can delete the folders yourself

## What Open Android DeX puts on your phone

To show the desktop, Open Android DeX installs the Open Android DeX launcher app on your phone and copies small helper programs there. While the desktop is open, Open Android DeX switches on a few Android developer settings, such as resizable app windows. When you disconnect, Open Android DeX puts the developer settings back the way the settings were before.

The launcher app asks Android for these permissions, and uses the permissions only for the desktop:

- **Notification access,** to show your phone's notifications on the desktop and on your computer
- **Accessibility,** for the title bars on app windows and for using your phone as a touchpad
- **Display over other apps,** for the taskbar and the Start menu
- **Files,** to move the files you drag in and to show your photos

Text messages in Linux are off until you click **Turn on**. The launcher app asks for no permission to read text messages. A helper program on your phone, started by your computer or by the launcher app, reads and sends the text messages for the program in Linux.

- Every program in your phone's Linux can read and send your text messages. The same is true for everybody you let into your phone's Linux, for example by remote access
- **Turn off** stops the helper program and deletes the copies of your text messages in Linux. Only text messages that you wrote and that have not been sent are kept on your phone
- **Turn off** deletes nothing in your phone's own messages app. When you delete a text message in Linux yourself, your phone deletes the text message too

## Connections the app makes for you

Open Android DeX only goes online to do what you asked for. We don't add anything about you to these connections. Like any download, the servers involved see your internet (IP) address, and the servers' own privacy policies apply.

- **Finding your phone on Wi-Fi.** Open Android DeX looks for your phone on your own network, the same way your computer finds a printer
- **Linux and Docker on your phone.** When you set up Linux, your phone downloads Ubuntu from Canonical's servers, and the apps you choose come from where the apps' makers publish the apps
- **Text messages in Linux.** When you click **Turn on**, your phone downloads Void Linux from the servers of the Void Linux project, and two small programs that show the picture of Linux (noVNC and websockify) from GitHub
- **Help links** open pages on github.com in your browser

## Remote access (off until you turn remote access on)

Remote access lets you reach your phone's Linux from your computer when the phone is somewhere else, for example with SSH. Remote access stays off until you turn remote access on, and turning remote access off stops all of the below.

- Only computers you pair with your phone can connect
- Connections are end-to-end encrypted. Nobody in between can read the connection, including us
- To let your computer find your phone, your phone publishes a connection key and relay address to a lookup service run by n0, the makers of the iroh networking software Open Android DeX uses
- When your phone and your computer can't connect directly, the encrypted traffic passes through n0's public relay servers, which can't read the traffic
- n0's services see your IP address, as any internet service does

## Permissions on Windows

The Microsoft Store version of Open Android DeX runs as a full desktop app (the runFullTrust capability). Open Android DeX needs full trust to start the two programs inside the download that talk to your phone: Android Debug Bridge (adb) and scrcpy. Open Android DeX also uses your network to reach your phone over Wi-Fi and, if you turn remote access on, from anywhere.

## Children

Open Android DeX is a tool for adults and isn't directed at children.

## Changes to this policy

If this policy changes, the new version will be posted on this page with a new date.

## Contact

Open an issue at https://github.com/dotnetdreamer/open-android-dex/issues

Open Android DeX is free software under the GNU General Public License version 3. The source code is at https://github.com/dotnetdreamer/open-android-dex
