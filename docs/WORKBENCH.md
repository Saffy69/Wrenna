# The Wrenna workbench

[Projects](#open-a-project) · [Shortcuts](#keyboard-shortcuts) · [Editing](#edit-and-preview) · [Project map](#project-map) · [Run and Git](#run-commands-and-review-changes) · [Assistant](#assistant-and-models) · [Extensions](#extensions) · [Collaboration](#collaboration) · [GitHub](#profile-and-github)

## Open a project

Choose **Open folder** or press **Ctrl O**. Select a recent project, use the system folder picker or type an absolute path. Press **Enter** to open the selection and **Esc** to cancel. You can also launch Wrenna from a shell. Substitute the path to the extracted executable if it is outside your PATH.

| Command | Opens |
| --- | --- |
| `wrenna` | Last available project. On first launch, a suitable working directory or the project chooser. |
| `wrenna .` | Current directory, even when you have another project saved |
| `wrenna "Route planner"` | A project at a relative or absolute path |
| `wrenna src/main.rs` | A file in its containing directory |
| `wrenna -- -notes.md` | A file whose name starts with a dash |
| `wrenna --sierra` | An editable copy of a trail guide with its own settings, chats and extensions |
| `wrenna --version`, `wrenna --help` | Version or command-line help |

**Compass** is an in-memory Rust example in the project chooser. Try a change in `src/main.rs` or search for `minutes`. To keep an edit, save a copy to a new absolute path in an existing directory. Compass starts fresh when reopened.

**Sierra** keeps your saved changes across launches. Open `sierra.json`, edit the first route name and watch the trail card update. Click the arrows below the chart to browse routes. With Rust 1.85 or newer installed, run `cargo test --quiet` in the terminal. From a source checkout, launch this copy with `cargo run --locked -p forge-desktop -- --sierra`.

**Mission Control** brings together files, sessions, changes and saved mission drafts. Write down a task in **New mission**, then return to it from **Drafts** in the same project. A draft is a local note. Saving one never starts a model request or a shell command.

## Keyboard shortcuts

Press **F1** for the full reference. Press **Tab** to customize an action, use **↑** or **↓** to select it, then press **Enter** and type your shortcut. **Esc** cancels recording and **Backspace** removes a recorded shortcut. Custom shortcuts work with either keymap. The built-in keys stay active.

| Task | Shortcut |
| --- | --- |
| Search commands and files | Ctrl K or Ctrl Shift P |
| Open a project or find a file | Ctrl O or Ctrl P |
| Open tabs, symbols, or saved-file search | Ctrl Shift E, Ctrl Shift O, Ctrl Shift F |
| Change picker while keeping the query | Tab or Shift Tab |
| Go to a line or line and column | Ctrl G, then enter a value such as `12:4` |
| Mission Control, Editor, Assistant, Collaboration, Model Cockpit, Extensions | Ctrl 1 through Ctrl 6 |
| Open Settings | Ctrl , |
| Toggle sidebar, inspector, or terminal | Ctrl B, Ctrl Shift B, Ctrl J |
| Split or unsplit the editor | Ctrl + backslash |
| New scratch tab, save, save as, close | Ctrl N, Ctrl S, Ctrl Shift S, Ctrl W |
| Next or previous tab | Ctrl Tab or Ctrl Shift Tab |
| Cut, copy, paste, select all | Ctrl X, Ctrl C, Ctrl V, Ctrl A |
| Undo and redo | Ctrl Z, Ctrl Y |
| Find, replace, select next or all occurrences | Ctrl F, Ctrl H, Ctrl D, Ctrl Shift L |
| Add a cursor above or below | Ctrl Alt ↑ or Ctrl Alt ↓ |
| Fold or unfold all | Ctrl Shift [ or Ctrl Shift ] |
| Suggestions, format, wrap | Ctrl Space, Alt Shift F, Alt Z |
| Adjust editor type size or image zoom, reset | Ctrl +, Ctrl −, Ctrl 0 |
| Switch theme or toggle glass | Ctrl Shift T or Ctrl Shift G |
| Full screen | F11 |
| Quit Wrenna | Ctrl Q |

On macOS, use **Command** for most Ctrl shortcuts. **Ctrl Tab**, **Ctrl Shift Tab**, **Ctrl Space** and **Ctrl + backtick** keep Control. So do **Ctrl M** and **Ctrl Shift M** for meetings and **Ctrl R** for Vim redo in Normal mode. Use **Option Command F** for Replace and **Shift Command Z** for Redo. Editor navigation uses **Ctrl Option ←** and **Ctrl Option →** on macOS, **Alt ←** and **Alt →** elsewhere.

On macOS, the **Wrenna** menu includes **Settings**, **Hide** and **Quit Wrenna**. **Command Q** checks for unsaved tabs. On Windows, **Alt F4** remains available for window close. In **Settings**, use **Tab** or the arrow keys to move, **Home** and **End** to jump, then **Space** or **Enter** to choose a control.

In Projects and Mission drafts, use the arrow keys or Tab to select a row and Enter to open it. The unsaved-changes dialog starts on **Keep editing**. In Tasks and the Run dialog, **↑** recalls earlier commands and **↓** returns to your unfinished input.

To change keymaps, open the palette and type **Use Vim** or **Use VS Code**. The Vim preset supports Normal, Insert, Visual and Visual Line modes, counts, motions, operators, an unnamed register, `:w`, `:q` and `:wq`. Press **i** to insert and **Esc** for Normal. Regular text entry remains active in chat and form fields.

Useful Vim motions include **h j k l**, **w b e**, **gg** and **G**. Try **v** or **V** to select, **y** to yank, **p** to paste, **3dd** to delete three lines, **u** to undo and **Ctrl R** to redo. The preset implements a subset of Vim in the editor. Neovim plugins and configuration are outside its scope.

## Edit and preview

- **Ctrl P** finds files. **Ctrl Shift O** jumps to a symbol in the active file. **Ctrl Shift F** searches saved project text. It respects ignore rules, skips hidden entries, `target` and `node_modules`, and shows up to 150 matches. In Compass it searches the in-memory files, including edits.
- Press **Ctrl N** for a scratch tab. Use **Save As** to create a new project-relative path such as `src/routes/day_one.rs`. Wrenna can create missing folders. Choose a visible path inside the project without parent-directory components or symbolic links. Text files must be UTF-8, at most 8 MiB, without NUL bytes.
- If the file on disk changed since you opened it, keep the tab, save your edits under another name and compare the two copies. Save or discard modified tabs before leaving a project. Unsaved changes are held in memory.
- In the VS Code preset, **Alt Shift ↓ / ↑** duplicates lines, **Ctrl Shift K** deletes lines and **Ctrl /** toggles comments. **Alt Shift F** formats JSON directly. For Rust and Go, install `rustfmt` or `gofmt` and make sure the editor can find the command on PATH.
- **Preview** shows the outline for supported source files, renders small Markdown documents and displays supported images. The route card is specific to Sierra. **Ctrl Shift B** toggles the inspector. Switch between **Preview** and **Assistant** from its header.

### Snippets and completion

In an HTML file, type `!` on a blank line and accept the HTML5 document with **Tab**. Replace the language, title and body in order. **Tab** advances, **Shift Tab** goes back and **Esc** ends placeholder navigation. Use **Ctrl Space** to ask for suggestions again.

Try `grid` in CSS, `fn` in JavaScript or TypeScript, `def` in Python, `test` in Rust and `main` in C or C++. Built-in language support also covers Java, Go, JSON and other formats. Completion combines templates, language keywords, local words and enabled extension snippets. The outline and syntax checks use the current document. They do not resolve types across the project.

## Project map

Open a project and choose **Project map** in Mission Control or the command palette. **Import symbols** brings the active file's outline into the diagram. Select a source node and choose its location to jump to the definition. Import again to pick up changes.

Choose **New**, select the node type, enter a label and notes and choose **Add node**. Drag a node to move it. To connect two nodes, select the first, choose **Link** and click the second. **Arrange** lays out the diagram by relationship. **Undo** restores the previous map change. Each project has its own JSON file under `maps` in the local app data folder. Variable and state notes are manual annotations.

## Run commands and review changes

**Terminal** runs an interactive shell in the project folder. Use **Ctrl + backtick** to reach it. Each tab has its own shell, working directory and command history. Open up to eight tabs and split the terminal to see two at once. **Ctrl C** interrupts the foreground job. Closing a terminal ends its session. A project switch closes that project's terminals.

- **Ctrl Shift T / W** opens or closes a terminal. **Ctrl Tab** selects another terminal while the shell has focus.
- **Ctrl Shift F** searches the visible terminal and up to 2,000 lines of scrollback. **Esc** returns to the shell. Use **Shift Page Up / Page Down** to scroll.
- Drag to select text. **Ctrl Shift C / V** copies or pastes. On macOS use **Command C / V / F**. Check pasted commands, especially multiline text that a shell can execute immediately.

**Run** and **Tasks** share a separate history of up to 64 one-off commands. Each starts in the project directory with `sh` on Linux and macOS or `cmd.exe` on Windows. Output streams into Tasks, which keeps the last 64 KiB. Use **Stop** to cancel. Agent commands use this same runner. Commands have your operating system permissions.

With Git on PATH, open the repository root and choose **Changes** or the Git menu.

1. Use **↑ / ↓** to select a path, **Enter** to inspect its diff and **Backspace** to go back. Large diffs are truncated at 64 KiB.
2. Press **Space** to stage or unstage a file. **Ctrl R** reloads status. Press **Ctrl Enter** to review staged changes. Check the paths, enter a commit message and confirm to create a local commit.
3. Press **Ctrl B** in the changes list to create or switch local branches on a clean checkout. Use **GitHub and local history** to sync with GitHub. Resolve merge conflicts with Git directly.
4. **Restore** replaces an eligible modified file with the staged version. Recheck the confirmation carefully. Wrenna first copies the previous working file to the local app data folder under `recovery` and reports the backup path.

## Assistant and models

Press **Ctrl 3** for Assistant or choose it in the editor inspector. Both views share your current conversation. **Ctrl N** starts a conversation, **Ctrl F** searches conversations and **Ctrl Tab** cycles through Chat, Agents, Tools and Models. **Shift Enter** adds a line. Drafts, references and chat history stay in memory per project until you quit.

### Work offline

Start with `/files` for open tabs and modified markers, `/outline` for symbols in the selected buffer or `/changes` for the latest Git status. These commands run locally, including when a provider is selected. Enable **Read files** under **Tools** for source context. If you just opened a file, give the outline time to update. Sierra also has a local example conversation with a sample edit.

### Connect a model

Open **Model Cockpit** with **Ctrl 5**, or go to **Models** in Assistant. Wrenna starts offline. Choose one connection for this window.

| Connection | Setup |
| --- | --- |
| **Ollama** | Start a local Ollama server with a model installed. Wrenna uses `http://127.0.0.1:11434/v1` without an API key. |
| **OpenAI & compatible** | Enter an HTTPS base including the version, the relative Chat Completions path, a model ID and an optional API key. Use the same option for compatible third-party gateways. |
| **Anthropic Claude** | Enter the API base, relative Messages path, model ID and API key. The default path is `messages` under `https://api.anthropic.com/v1`. |
| **Launch environment** | Set `FORGE_AI_BASE_URL` in the launch environment. Choose an OpenAI-compatible base, including the version segment if required. The client appends `/models` and `/chat/completions`. |

Wrenna reads the Forge system’s `FORGE_*` launch settings. For the compatible API, `FORGE_AI_MODEL` preselects a model and `FORGE_AI_API_KEY` supplies an optional bearer token. Supply keys through your own private launch environment. Keep secrets out of project files, command history, URLs, prompts and attachments. Use HTTPS for remote servers. HTTP is supported only on loopback. URLs with embedded credentials, queries or fragments are rejected.

For example, with an existing compatible server on this computer, launch from a POSIX shell with the following command.

```sh
FORGE_AI_BASE_URL=http://127.0.0.1:8080/v1 wrenna .
```

In PowerShell, set the environment variable in the shell that launches the app.

```powershell
$env:FORGE_AI_BASE_URL = 'http://127.0.0.1:8080/v1'
.\wrenna.exe .
```

Choose **Launch environment** in the app after launch. **Discover models** contacts the selected provider to list models. You can also enter an exact model ID manually. A provider may charge for requests or retain content. Check its terms before sharing work.

**Use connection** applies the connection to the current window. The optional keychain switch replaces the one saved model connection, including its host, endpoint, model and key. **Use saved connection** restores it on request. **Forget saved connection** removes the saved entry. Switch to **Offline** to stop using an active connection. A blank key never borrows a previous key.

Under **Subscription sign-in**, **Codex with ChatGPT** and **Claude Code** launch the corresponding official CLI from your PATH in the project's Terminal. Install the provider's CLI separately and sign in there if your plan supports it. The CLI uses its own permissions, history and authentication. Wrenna does not copy the subscription token into an API connection.

### Run an agent

1. Choose a model with tool calling. In **Tools**, select what the agent can request. A fresh project enables reading. Editing also requires reading. Commands, Git changes, GitHub access, collaboration drafts, extensions and project planning have separate controls. Changing access stops a running agent.
2. In **Agents**, choose **Developer**, **Reviewer** or **Researcher**. Edit the goal and press **Enter**. Review the exact prompt, destination, files, optional history and tool list. Confirm with **Ctrl Enter**.
3. The agent can maintain a plan and make up to 24 tool calls. Review the proposed action. **Allow once** performs it. **Decline** reports the decision without executing the action. Commands can access files outside the project. An approved GitHub operation can publish content to other people.
4. Inspect each result. **Share result** sends it back to the configured provider. **Withhold** sends a refusal without the result. Check for secrets and proprietary code before sharing. Large results are truncated. Older tool exchanges can leave the model's context as the task grows.
5. **Edit files** writes reviewed replacements to disk, up to 12 files in one batch. Save dirty tabs first. The agent checks every original before writing. An I/O error during the batch can leave earlier files saved. Inspect **Changes** and run tests. For a buffer-only suggestion use **Suggest edit** instead.
6. **Alt S** stops the request. A stopped request cannot recall sent data or reverse completed actions. Look under **Agents → View agent sessions** for previous plans and decisions in this project's conversation history. Switching chats or projects stops a running task. Chat history lasts until the app closes.

The agent can prepare a team draft, create a mission or map node, list installed extensions and insert a template. You decide when to send a collaboration draft. Agent access to a shell is as broad as your own shell access. It can change files or send data even when other tools are disabled.

### Review a request and apply an edit

1. Start a regular chat with **Ctrl N** and type a question. Use **Alt F** to attach open text buffers. The shared snapshots include unsaved changes and file names. The limit is eight buffers and 96 KiB combined.
2. For an edit, attach one nonempty text buffer and choose **Suggest edit** with **Alt E**. For a question, attachments are optional. Press **Enter** to review the destination, model, prompt and context.
3. **Alt H** includes the last successful exchange from the same conversation, model and connection for this request. Press **Ctrl Enter** to confirm. **Alt S** stops a response in progress. Data already sent can still reach the provider.
4. Review a proposed change as a diff. The model must describe one unambiguous replacement. **Ctrl Alt O** opens the file and **Ctrl Alt C** copies the patch. Enable **Read files** and **Edit files** in **Tools** before **Ctrl Alt A** to apply it.
5. Apply changes the editor buffer. Check the result before saving with **Ctrl S**. **Ctrl Alt Z** undoes an unchanged, unsaved proposal. If the file, tab or project changed, request a fresh suggestion.

Regular chat responses cannot call tools. Review generated code as you would any proposed patch.

## Extensions

Press **Ctrl 6**. Browse the bundled catalog offline. **Ctrl R** refreshes listings from GitHub. **Ctrl F** searches by name, ID, action or prefix and **Alt F** filters results. **Enter** opens a pack. Use **Ctrl Tab** to change sections, **Tab** to move between actions and **Enter** to choose one. **Alt M** opens the catalog menu.

Choose **Install** and review the confirmation. Wrenna downloads that version from [Saffy69/Wrenna](https://github.com/Saffy69/Wrenna/tree/main/extensions), verifies its size, SHA-256, format and compatibility, then stores it in the current profile. Installed packs work offline across projects. Updates need confirmation. Disable a pack to hide its contributions, repair a damaged copy or uninstall it. Inserted text stays in your files.

- **Snippet** — Install **Rust Field Kit**, open a Rust file, type `rsfreq` and press **Ctrl Space**. Accept the suggestion and inspect the inserted function.
- **Template** — Choose **Open** to create an unsaved tab. Use **Save As** to name the new file.
- **Prompt** — Choose **Draft** to add text in Assistant. Check the draft and context before sending.

Forge 1.0 packs contain text contributions. They cannot install executable hooks, launch background services or send requests. VS Code marketplace packages require a different runtime. To propose a new pack, see the [contributor guide](https://github.com/Saffy69/Wrenna/blob/main/extensions/README.md).

## Collaboration

Press **Ctrl 4** and choose **Live sessions** to start offline, host or join. Wrenna saves history and attached files locally per project. Reopen a session from **Saved**. **Export…** creates a separate plaintext `.forge-session` file. See the [Live sessions guide](LIVE_SESSIONS.md) for sharing history, importing a copy and joining Jitsi calls.

Hover over a message in the main chat and choose **Reply in main chat** (the curved arrow). The composer shows the author and a short excerpt. Choose another message to change the quote, or press **Esc** or click **×** to remove it and keep your draft. Press **Enter** to post the reply in the main chat. Click a quote to find the original message in the room.

**Ctrl N** focuses the main composer. From there, **Ctrl Shift R** selects the newest message to quote. Press it again to cycle through older messages.

Choose **Start thread** or **Open thread** (the speech bubbles) for a separate discussion. **Ctrl R** toggles the thread panel. You can add messages to a thread, but the Reply arrow is only available in the main chat. The two composers keep separate drafts.

**Ctrl F** searches the current conversation. Press **Enter** on a match to reveal it in the thread panel. Drafts and pins last for the session. Sent messages persist locally per project.

Shared-folder chat is separate from live sessions. Choosing a shared folder writes sent messages to its `FORGE-chat` directory. Anyone with access can read them. Names are unverified. In shared-folder chat, attachments share relative paths only. Code you paste or insert becomes message text. Switching projects leaves the shared folder. Sierra's sample direct messages are local notes.

## Profile and GitHub

Choose the avatar at the bottom of the sidebar or Extensions rail. You can also press **Ctrl K** and search for **Profile and GitHub**. **Workspace** shows up to 12 recent projects and counts for the current project’s open tabs. Select a project or file to open it. Use **Tab** and **Shift Tab** to move between controls, **Enter** to choose one and **Esc** to cancel a pending request, go back or close the sheet.

Choose **View a public profile** and enter a GitHub username to preview a public account while signed out. Closing the sheet clears this preview. To connect your own account, choose **Sign in with GitHub**.

1. Wrenna includes the public OAuth client ID. A custom OAuth app must have **Device Flow** enabled. The app owner can enable this under [GitHub Developer settings → OAuth Apps](https://github.com/settings/developers). You can also set `FORGE_GITHUB_CLIENT_ID` when launching or building Wrenna. A launch setting overrides the build setting. Never enter a client secret, password or personal access token.
2. Choose **Copy code**, then **Open GitHub**. At [github.com/login/device](https://github.com/login/device), enter the temporary code. Verify the app and requested permissions before approving. Profile-only sign-in requests no OAuth scopes. Repository authorization separately requests the broad `repo` scope. Return to Wrenna to see your profile.
3. Choose **Account → Save sign-in** to store the sign-in in the system keychain. This replaces any previously saved Wrenna GitHub sign-in. Otherwise the session ends when you quit. On a later launch choose **Saved sign-in → Use saved sign-in** to connect again. Wrenna only checks the keychain on request.
4. **Forget saved sign-in** removes the saved entry while you continue using the current session. **Sign out** disconnects this account and removes its saved entry. If removal fails, unlock the keychain and retry **Forget saved sign-in**. Revoke app access separately under [GitHub Settings → Applications](https://github.com/settings/applications).

Use **Refresh profile** for a new snapshot. The chart groups up to 100 recent public events in local time. GitHub can delay or omit events, and the first day may be incomplete. Select an event to open its GitHub page or repository. **Repositories** shows up to six public repositories ordered by recent pushes. Wrenna keeps GitHub identity separate from collaboration names.

### Repositories and reviews

Open **GitHub and local history** from the command palette. **Local history** and **Local diff** work without an account. For GitHub access, choose **Connect GitHub** or **Authorize repositories**. The `repo` scope allows reading and writing private repositories your account can access. Organization policies may require separate approval.

- **Repositories** lists accessible projects. Select one or enter `owner/name`. Choose **Create repository** for a new project. Check visibility before confirming. **Clone** needs a new absolute folder under an existing directory.
- **Fetch**, **Pull · fast-forward** and **Push** use the matching GitHub origin. Save open edits and start with a clean checkout before pulling. If branches diverge, merge or rebase manually. Push sends commits from the current branch.
- Choose **Issues** or **Pull requests**, then select an item to read its details and conversation. Use the actions to create, edit, comment, close or reopen. For a pull request, inspect **Changed files** before approving, requesting changes or merging. **Activity**, **Branches**, **Commits** and **Compare** show repository history. Large patches may be shortened or absent.
- Review the destination, operation and content before confirming a write. Agent GitHub tools require their own permissions and one-time decisions. A completed push, comment or merge cannot be undone by stopping the agent.
