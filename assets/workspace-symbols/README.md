# Workspace toolbar symbols

These PNG assets are native macOS SF Symbols for the Decodex macOS interface.
The renderer uses a regular 14-point symbol in a 16-point box, sampled at 3x.
The client embeds the symbols in its executable for development and packaged builds.

| Asset | System symbol | Action |
| --- | --- | --- |
| sidebar.png | sidebar.left | Toggle the left sidebar |
| graph.png | sidebar.right | Toggle the work graph panel |
| expand.png | arrow.up.left.and.arrow.down.right | Expand or restore the graph |
| settings.png | gearshape | Open settings |
| close.png | xmark | Close a panel or work tab |
| plus.png | plus | Zoom in |
| minus.png | minus | Zoom out |
| back.png | arrow.left | Back or parent graph scope |
| forward.png | arrow.right | Forward in navigation history |
| send.png | paperplane | Send a message |
| waveform.png | waveform.mid | Start a voice conversation |
| stop-response.png | stop.fill | Stop the response |
| bookmark.png | bookmark | Save a reply |
| bookmark-selected.png | bookmark.fill | Remove a saved reply |
| activity-edit.png | pencil | Edit a message |

Regenerate on macOS with the host Swift toolchain:

```sh
swift scripts/macos/generate_workspace_symbols.swift assets/workspace-symbols
```

The generator fails if the host does not provide a named system symbol. It does
not install a font, package, runtime or toolchain.
