# ok_bloody_roar_pak_builder

Makes the game paks of Bloody Roar 1, 2 and 3 for [OpenKumite](https://github.com/openkumite/openkumite) from your own discs.

[Download `bloody_roar.builder`](https://github.com/openkumite/ok_bloody_roar_pak_builder/releases/latest) and add it in OpenKumite (GAME DATA, GAME PAKS, ADD A PAK OR BUILDER), then choose your disc. Or make the pak from source:

```sh
sh build_logic.sh
cargo run --release -- br1 br1.pak --br1 "/path/to/Bloody Roar.cue" --br2 "/path/to/Bloody Roar II.cue"
cargo run --release -- br2 br2.pak --br2 "/path/to/Bloody Roar II.cue"
cargo run --release -- br3 br3.pak --br3 "/path/to/Bloody Roar 3.iso"
```

Without arguments it lists each game's optional inputs. Open a pak with `openkumite br2.pak`, or add it in the launcher.
It holds data from your discs: keep it for your own use.

- `docs/`: [how to play](docs/playing.md) and how the logic is built
- `game/`: the games' logic (rules, menus, modes, picture), one for all three
- `build_logic.sh`: builds the logic as WASM into `logic/` (not in git), which goes into the paks
- `src/`: the pak builder. [ok_br1_converter](https://github.com/openkumite/ok_br1_converter), [ok_br2_converter](https://github.com/openkumite/ok_br2_converter) and [ok_br3_converter](https://github.com/openkumite/ok_br3_converter) read the discs

`sh check.sh` runs every check.
