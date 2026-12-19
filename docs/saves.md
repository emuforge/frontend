# Saves and savestates

emuforge shares save directories directly with each standalone emuforge emulator so you can switch
between launching games from the frontend and running a standalone emulator without converting or
copying files.

## Shared battery saves and memory cards

When you launch a game through an official emuforge core, its SRAM, EEPROM, flash, memory card,
and persistent disk saves live inside that emulator's own standard data folder (for example
`~/.local/share/nesemu`, `~/.local/share/ps1emu`, or `~/.local/share/n64emu` on Linux).

Third-party libretro cores store their isolated saves and core options under
`<data_dir>/libretro/<core_name>/`.

## Visual savestate slots and save protection

- Every emuforge core exposes **10 savestate slots** inside the in-game pause menu, each displaying
  a captured frame thumbnail and timestamp.
- **Automatic battery-save backup:** before loading a savestate that would roll back in-game
  battery/memory-card progress, `forge-app` snapshots the current save file (retaining the last 10
  distinct backups) so an accidental load never permanently destroys progress.
- **Versioned savestate safety:** emuforge cores use `forge-state` versioned sections; if a
  savestate file is corrupt or incompatible, loading fails cleanly without disturbing the running
  game or overwriting existing saves.

## Managing and backing up saves

Open **Settings -> Saves** (or **Game Saves** inside the in-game pause menu) to inspect per-game
battery saves and savestate slots, export normalized backups, or clean up unused slots.

## With a server's library

A server ([emuserver](https://github.com/emuforge/emuserver)) keeps the saves of its games for every
device. One save of each game is in use: the one that was written last. Before a game starts, the app
gets it, and after the game ended, what it kept goes back. Without the server, the game plays on with
the save that is here, which goes there the next time.

**Saves...** in a game's menu, and **Settings -> Saves**, show all of them, each with its device and
date, to take another one into use or to delete one. The ten slots of savestates are the same on every device and in the browser, with the last state that was saved in each; an Xbox game's stay on the device, as they are large.
