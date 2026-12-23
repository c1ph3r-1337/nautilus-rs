# Keyboard Shortcuts & CLI Reference

## Navigation & View
| Shortcut | Action |
| :--- | :--- |
| `Alt+Left` / `Alt+Right` | Navigate Back / Forward |
| `Alt+Up` | Go to Parent Folder |
| `Ctrl+L` | Edit Pathbar Location |
| `Ctrl+T` / `Ctrl+W` | New Tab / Close Tab (or Cancel Chooser) |
| `Ctrl+H` | Toggle Hidden Files |
| `Ctrl+1` / `Ctrl+2` | List View / Grid View |
| `F9` | Toggle Sidebar |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom Grid In / Out / Reset |
| `F5` / `Ctrl+R` | Refresh Current Directory |
| Arrow Keys / `Enter` | Move Selection / Open Item |
| `Space` | Quick Preview Selected File |
| `Escape` | Dismiss Modal, Popover, Pathbar, or Search |

## Search
| Shortcut | Action |
| :--- | :--- |
| *Type any text directly* | Opens bottom-right **Type-to-Search** box with live **Current** / **Everywhere** toggles and result count |
| `Ctrl+F` | Opens / toggles top Headerbar Search Bar |

## File Operations
| Shortcut | Action |
| :--- | :--- |
| `Ctrl+Shift+N` | Create New Folder |
| `F2` | Rename Selected Item |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / Cut / Paste |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / Redo Last File Operation |
| `Ctrl+A` | Select All |
| `Delete` / `Shift+Delete` | Move to Trash / Delete Permanently |
| `Alt+Enter` | Open Properties |

---

## CLI Subcommands & Flags

```text
nautilus-rs [PATH...]
nautilus-rs --chooser [PATH]          # Open single-file chooser, print path to stdout
nautilus-rs --multiple [PATH]         # Open multi-file chooser
nautilus-rs --select-folder [PATH]    # Open folder picker
nautilus-rs --save <FILENAME> [DIR]   # Open Save File dialog
nautilus-rs --portal-daemon           # Run headless XDG FileChooser D-Bus portal listener
nautilus-rs lock <FOLDER>             # Lock & encrypt a folder from terminal
nautilus-rs unlock <FOLDER>           # Decrypt & unlock a folder from terminal
nautilus-rs status <FOLDER>           # Check LOCKED / unlocked status
```
