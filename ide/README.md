# Palm IDE

Palm's "IDE ↗" button (top right of Palm's window) opens the project in Palm IDE: Palm's own editor, with Palm's agent beside the code.

Palm IDE is a fork of VS Code, made into Palm's editor the way Cursor is. It is built from [VSCodium](https://github.com/VSCodium/vscodium), the MIT-licensed build of the VS Code sources. Microsoft's own VS Code build is not used, because its licence doesn't allow rebranding.

## What the fork changes

- **Name and identity.** The app, its menus, About panel, processes (`Palm IDE`, `Palm IDE Helper…`), bundle id (`app.palm.ide`), data folders (`~/.palm-ide`, `~/Library/Application Support/Palm IDE`), URL scheme (`palm-ide://`) and command-line tool (`palm-ide`).
- **Artwork.** Palm's app icon, a Palm document icon for files it opens, and the Palm logo in the empty editor and inside the window, all generated from `assets/brand` by [`brand.py`](brand.py).
- **Text.** "VS Code", "Visual Studio Code" and "VSCodium" are renamed to Palm IDE wherever people read them: the UI, messages and the built-in extensions' pages. [`rebrand.py`](rebrand.py) does this and recomputes the checksums the editor uses to verify its own files. Web addresses, code identifiers and licence notices are left as they are.
- **Links.** No Help-menu links, update checks or issue reports go to VSCodium or Microsoft.
- **Palm's agent, built in.** [`extension/`](extension) adds:
  - the agent in the right-hand side bar, opening with the composer at the top like Cursor's "New Agent";
  - the Palm Dark and Palm Light themes, with a **Palm › Appearance** setting (Match System, Palm Light, Palm Dark) and a ◐ button in the agent's header to switch. Choosing a theme any other way also stops the editor following the system, so the theme you pick is the one you see;
  - Palm's signature light streak behind the empty editor in both themes, drawn by the same code as Palm's home screen (`examples/palm_ide_wallpaper.rs`) and styled by [`workbench.css`](workbench.css);
  - a Cursor-like layout: activity icons across the top of the side bar, a plain centred title, no welcome page or tips, and the editor's own AI chat turned off.

## Build it

```sh
ide/build.sh --download                       # fetch the latest VSCodium release (about 200 MB), checked against GitHub's digest
ide/build.sh --zip VSCodium-darwin-arm64-….zip # or use a release zip you already have
```

Both install `~/Applications/Palm IDE.app`. Palm finds it there or in `/Applications`. The artwork step needs Python with Pillow (`pip3 install pillow`).

Palm IDE isn't built into this repository's `target/` folder. An editor treats everything inside the folder it has open as part of that project, so with this repository open it would hold back its own built-in agent until the folder was trusted.

## The agent

Each message runs one turn of OpenCode (`opencode run --format json`) in the workspace and continues the same session, the same way Palm drives it.

- It starts on Palm's default model; the picker lists every model OpenCode offers.
- Agent mode edits files and runs commands. Ask mode only reads and plans.
- ⇧⌘L starts a new agent, ⌘L adds the selection to the chat and ⌘I focuses the agent.
- The open file and selection go along with each message; click the chip to leave them out.
- In a folder you haven't trusted yet, the agent waits and offers to trust it, because it edits files and runs commands.
