# FORGE workbench

Start `forge` in a project directory. FORGE restores the last available project on later launches. Press **Ctrl O** to choose a folder or reopen a recent project. To try an editable example with separate settings and history, run `forge --sierra`. Its copy of Sierra keeps your saved changes.

From a source checkout, use `cargo run --locked -p forge-desktop` or add `-- --sierra` for the example.

| Keys | Destination |
| --- | --- |
| Ctrl 2 | Editor |
| Ctrl 3 | Assistant |
| Ctrl 4 | Collaboration |
| Ctrl 6 | Extensions |
| Ctrl K | Command palette |
| Ctrl Shift T | Switch between Ivory and Charcoal |
| F1 | All shortcuts |

## Profile and GitHub

Choose the avatar at the bottom of the sidebar or Extensions rail. You can also press **Ctrl K** and search for **Profile and GitHub**. **Workspace** shows up to 12 recent projects and counts for the current project’s open tabs. Select a project or file to open it. Use **Tab** and **Shift Tab** to move between controls, **Enter** to choose one and **Esc** to cancel a pending request, go back or close the sheet.

Choose **View a public profile** and enter a GitHub username to preview a public account while signed out. Closing the sheet clears this preview. To connect your own account, choose **Sign in with GitHub**.

1. When prompted for a client ID, use the public Client ID of a trusted GitHub OAuth app with **Device Flow** enabled. The app owner can enable this under [GitHub Developer settings → OAuth Apps](https://github.com/settings/developers). You can also set `FORGE_GITHUB_CLIENT_ID` when launching or building Forge. A launch setting overrides the build setting. Never enter a client secret, password or personal access token.
2. Choose **Copy code**, then **Open GitHub**. At [github.com/login/device](https://github.com/login/device), enter the temporary code. Verify the app and requested permissions before approving. Forge requests no OAuth scopes. Return to Forge to see your profile.
3. Choose **Account → Save sign-in** to store the sign-in in the system keychain. This replaces any previously saved Forge GitHub sign-in. Otherwise the session ends when you quit. On a later launch choose **Saved sign-in → Use saved sign-in** to connect again. Forge only checks the keychain on request.
4. **Forget saved sign-in** removes the saved entry while you continue using the current session. **Sign out** disconnects this account and removes its saved entry. If removal fails, unlock the keychain and retry **Forget saved sign-in**. Revoke app access separately under [GitHub Settings → Applications](https://github.com/settings/applications).

Use **Refresh profile** for a new snapshot. The chart groups up to 100 recent public events in local time. GitHub can delay or omit events, and the first day may be incomplete. Select an event to open its GitHub page or repository. **Repositories** shows up to six public repositories ordered by recent pushes. Forge keeps GitHub identity separate from collaboration names and sends no local project files to GitHub.

## Keyboard shortcuts

In **Settings → Keyboard shortcuts**, choose **VS Code** (the default) or **Vim / Neovim**. **F1** opens the current reference from any workspace. With **Customize** selected, choose a command, press **Enter**, then press a shortcut to save it. **Esc** cancels recording. **Delete** removes the selected custom shortcut. Custom shortcuts work with both presets, and the original bindings remain available. The Sierra example stores its preferences separately.

The VS Code preset includes **Alt Shift ↓ / ↑** to duplicate lines, **Ctrl Shift K** to delete lines, **Ctrl D** to select the next match and **Ctrl Shift P** to open commands. FORGE keeps its workspace shortcuts in both presets.

Vim / Neovim provides native modal editing in source buffers. Press **i** to type and **Esc** to return to Normal mode. Move with **h j k l**, **w b e**, **gg** and **G**. Use **v** or **V** for character or line selection, **d** to delete, **y** to yank and **p** to paste. Try **3dd**, **dw**, **u** and **Ctrl R**. **:w**, **:q** and **:wq** use the editor’s usual safeguards for unsaved files. This is a subset of Vim commands. FORGE does not start Neovim or load its plugins or configuration.

## Editor and Assistant

Open the **Assistant** tab beside Preview in the editor. **Ctrl Shift B** shows the right panel if hidden. Type `@` to reference an open tab or `/` to see local commands. Press **Ctrl 3** to continue the same draft in the full view. Here **Ctrl Shift B** toggles the Context panel.

- `/outline` lists symbols in the selected buffer, including unsaved edits. Allow a moment for indexing.
- `/files` lists open tabs and marks modified files.
- `/changes` summarizes the latest Git status available to FORGE.

With chat focused, **Ctrl N** starts a conversation, **Ctrl F** searches history and **Ctrl Tab** cycles through Chat, Agents, Tools and Models. **Enter** sends and **Shift Enter** adds a line. Chats, drafts and file references stay in memory per project. No AI provider is connected. Agent roles can prepare a command for you to send. Model routing, workspace search and terminal permissions are previews.

In Sierra, search for **Trail time display** to review a sample change. **Ctrl Alt A** takes you to Tools if permissions are missing. Enable **Read files** and **Edit files**, then press **Esc** and **Ctrl Alt A** to apply. Read access also controls source links and `/outline`. These permissions apply across projects until you quit.

**Ctrl Alt O** opens the proposed change in the editor. **Ctrl S** saves the active file. To undo the unchanged, unsaved proposal, return to the conversation and press **Ctrl Alt Z**. If the file changed elsewhere, review it in the editor. Save or close modified tabs before switching projects.

## Collaboration

Press **Ctrl 4** and choose **Live sessions** to start offline, host or join. FORGE saves history and attached files locally per project. Reopen a session from **Saved**. **Export…** creates a separate plaintext `.forge-session` file. See the [Live sessions guide](LIVE_SESSIONS.md) for sharing history, importing a copy and joining Jitsi calls.

Hover over a message in the main chat and choose **Reply in main chat** (the curved arrow). The composer shows the author and a short excerpt. Choose another message to change the quote, or press **Esc** or click **×** to remove it and keep your draft. Press **Enter** to post the reply in the main chat. Click a quote to find the original message in the room.

**Ctrl N** focuses the main composer. From there, **Ctrl Shift R** selects the newest message to quote. Press it again to cycle through older messages.

Choose **Start thread** or **Open thread** (the speech bubbles) for a separate discussion. **Ctrl R** toggles the thread panel. You can add messages to a thread, but the Reply arrow is only available in the main chat. The two composers keep separate drafts.

**Ctrl F** searches the current conversation. Press **Enter** on a match to reveal it in the thread panel. Drafts and pins last for the session. Sent messages persist locally per project.

Shared-folder chat is separate from live sessions. Choosing a shared folder writes sent messages to its `FORGE-chat` directory. Anyone with access can read them. Names are unverified. In shared-folder chat, attachments share relative paths only. Code you paste or insert becomes message text. Switching projects leaves the shared folder. Sierra's sample direct messages are local notes.

## Extensions

Use **Ctrl F** to search, **Alt F** to filter and **Enter** on a listing to manage it. **Ctrl Tab** cycles detail tabs. **Tab** moves through actions and **Enter** activates one. Click the example filename to open a scratch tab.

The catalog is a local preview with illustrative listings. Install and update choices persist across the profile. The selected listing, detail tab and switches belong to the project. Commands copy text. No extensions or commands run. Resource links open in your browser.

## Quick desktop check

On a Linux desktop with `forge` on your PATH, start a temporary project in a subshell. The two launches use the same temporary profile. The printed directory holds the test data.

```sh
(
  set -e
  root=$(mktemp -d)
  echo "$root"
  export XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data" XDG_CACHE_HOME="$root/cache"
  mkdir "$root/Mesa"
  cd "$root/Mesa"
  printf 'fn main() {}\n' > main.rs
  forge
  forge
)
```

1. On the first launch, add a comment without saving. Check that `/files` shows **Modified**. Leave an Assistant draft and open an extension example. Close its scratch tab and verify the comment survived. Undo the comment.
2. Send a local message in Collaboration and change an extension setting. Use **Ctrl O** to **Explore the sample project**. Verify that the draft, message and setting stay in Mesa. Choose **Open current folder** to return and check all three.
3. Quit with Assistant visible. On the second launch, send `/outline` and look for `main`. The earlier draft should be gone. Check that the local message and extension setting remain.
