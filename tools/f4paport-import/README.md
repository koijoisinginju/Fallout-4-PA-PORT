# Fallout 4 power armor resource tools

The importer reads the player's installed game data, builds resources locally and
keeps the generated files out of source control. Do not distribute the generated
package. Neither this directory nor the Git checkout is a game-data source.

## Windows tools

Follow the [Windows build guide](../../README.md#building-from-source) from the repository root.
The [setup script](upstream_inputs.py) restores the build inputs from
[NVForever v0.9.0](https://github.com/LootJunkieAzza/NVForever/tree/a7f5fb5285e0f3163f8e45390462294e01ad24b8).

The builder verifies PyNifly V30.3.0 and FFmpeg 9.1 and includes their notices.
To use local copies of both archives, pass `--archives DIRECTORY` to `build_windows.py`.

## Launcher and current support

Use **Prepare F4PAPORT** in the launcher to generate, validate and install the local package from both games. To play New Vegas without the port, uncheck **Enable F4PAPORT**.

## Development-only offline validation

The bundled prepare_runtime.py can generate a stock-donor test output from the
installed games. Pass --offline-next pointing to an empty directory and --home
pointing to a different empty scratch directory, both outside the game
installations. Use --help for the required game Data and executable paths.
Optionally pass --frame-only to omit exterior plates in the test output.
The tool checks required archives and regenerates the resource paths; it never
installs this offline output or marks it playable. Keep it outside the source
checkout and never add it to Git.

The Python modules are project source. Identifiers and archive filenames select
inputs from the player's installations. The code reads those files at run time;
it includes no embedded game files, animation samples, private scene, or
generated mesh data.
