# Live sessions

Press **Ctrl 4** for Collaboration and choose **Live sessions**, or press **Ctrl K** and search for **Live sessions**.

Wrenna automatically saves session history and attached files on each participant’s device, per project. There’s no cloud chat database. **Only Export creates a `.forge-session` file.** You can quit and reopen a session without exporting it.

## Start or reopen offline

- Choose **New session**, enter a **Session name** and **Display name**, then choose **Offline** → **Create offline**.
- In the same project, choose **Saved**, select the session, check your **Display name** and choose **Offline** → **Open offline**.

## Host

Choose **New session** or select a session in **Saved**. From an open offline session, choose **Current** → **Host session…**. Check your display name and choose a network.

- **Host on LAN** uses encrypted direct connections without relays. The invite includes local addresses.
- **Host on Internet** uses public n0 relays to help peers connect. Relays may carry encrypted traffic. Operators can see IP addresses, endpoint IDs, timing and sizes. Availability varies.

In either mode, peers may see each other’s network addresses. Confirm with **Start hosting** for a new session or **Host & share history** for a saved one.

Choose **Copy invite** and share it privately. Protect clipboard history too. Anyone with the invite can join until hosting ends and keep the full history across all channels, including offline messages and files. Names are unverified.

## Join

Copy the host’s current invite. In **Join**, enter a **Display name** and choose **Paste invite**. Wrenna checks it offline. Review the network and sharing notice before connecting.

- **Join session** saves the group’s history and files here.
- **Join & share history** appears if this project already has the session. It sends the entire saved session to the host for merging and sharing with participants, including offline additions. Close the sheet to decline.

While **Connecting**, wait for sync or choose **Cancel connection**. **Hosting** identifies the host’s connection and **Live** a guest’s. Open **Live sessions** to see who’s online. A host can accept eight guests, including pending connections.

## Finish for the day

Closing the sheet leaves the connection running. In **Live sessions**, choose **End hosting** for everyone or **Disconnect** as a guest. Switching projects or quitting also ends your connection. Everyone keeps their own copy. Once offline, keep working, export a copy or choose **Return to local chat**.

Ending hosting invalidates the invite. Next time, pick one person with the saved session to host. Everyone else can join with the fresh invite to merge offline work.

## Messages and files

- Hover over a message and choose **Reply in main chat**. Or press **Ctrl N** to focus the main composer, then **Ctrl Shift R** to quote the newest message. Repeat to cycle back. **Esc** clears the quote. **Enter** posts a separate main-chat reply.
- **Start thread** or **Open thread** opens a separate draft. Replies stay in one flat thread. **Ctrl R** toggles the panel. Use the heart or thumbs-up to toggle a reaction.
- Choose **New messages** or **New thread reply** to jump to an incoming message. These markers are local to your connection and clear when you read the latest messages.
- In either composer, press **Ctrl U** or click the paperclip. Use **Browse…** or enter a full path, then choose **Attach** to copy the file into your draft. **Ctrl Shift U** removes the last attachment. **Enter** sends the copied bytes with or without text. Other project files, drafts and local chats stay private.
- Received files are already in local history. To extract one, choose **Save as…**, specify a new path and choose **Save**. Wrenna never overwrites or opens it. Check the source before opening any file.

Each message allows 8 KiB of text and four regular files with distinct names, up to 4 MiB each. The whole session, including reactions and meeting invitations, is limited to 10,000 entries and 24 MiB of encoded data. Encoding increases file size.

## Export or import a copy

**Local history and exports are plaintext.** Keep both private. Each export is a snapshot.

1. Once offline, choose **Export…** in **Current** or on a selected session in **Saved**. Use **Browse…** or enter a full path, then choose **Export**. Wrenna adds `.forge-session` if needed and never replaces a file.
2. In the destination project, choose **Live sessions** → **Saved** → **Import…**. Select a trusted `.forge-session` file and confirm **Import & merge**. Import works offline and never runs the contents.
3. Wrenna selects the imported session. Enter a display name to open it offline or host. Matching session IDs merge additions and skip exact duplicates. Invalid, oversized or conflicting data is rejected.

## Jitsi meetings

Press **Ctrl M** for **Audio** or **Ctrl Shift M** for **Video**. In General, choose **Share in #General** when connected or **Save to #General** offline. This posts a separate invitation and preserves your draft. Offline invitations sync when you share the session.

**Copy link** copies the URL. Only **Join in browser** opens `meet.jit.si`. Joining requires internet even for LAN or offline chat. Your browser determines whether a new window opens.

**Audio** asks Jitsi to start with video off. Control the camera and microphone, share your screen and leave the meeting in Jitsi. A moderator may need to sign in. Anyone with the link can try to join. Posted links remain in history and exports.

## Recovery

- **Connection failed** or **Connection cancelled** can leave a first-time guest without history. Open **Live sessions** and try **Join** again or choose **Return to local chat**. Check the invite, network and host capacity.
- **Disconnected · Offline** means the live connection ended. Continue locally and rejoin when the host is available.
- For an **Unconfirmed** send, **Retry** uses the same entry. **Edit as new** can duplicate a message if the original arrived. Reactions and meeting invitations offer **Dismiss** instead.

See the [workbench guide](WORKBENCH.md) for other Collaboration shortcuts and shared-folder chat.
