# Fallout 4 PA PORT

An independent clean-room port of Fallout 4’s power armor to *Fallout: New Vegas* on [NVForever](https://github.com/LootJunkieAzza/NVForever).

## F4PAPORT v0.1

[Release notes](https://github.com/koijoisinginju/Fallout-4-PA-PORT/releases/tag/v0.1) · [Download the v0.1 source ZIP](https://github.com/koijoisinginju/Fallout-4-PA-PORT/releases/download/v0.1/F4PAPORT-source-release.zip)

v0.1 adds 94 modular armor parts, a six-slot frame inventory with one-click swaps, fixes for spawned frames, and improved older-save compatibility. See [console commands and armor IDs](https://github.com/koijoisinginju/Fallout-4-PA-PORT/blob/0cd46a892a1a1d9ec0c99e88a9d487b05bc87095/docs/F4PAPORT-commands.md).

Extract the ZIP, [build it on Windows](#building-from-source), and open `nvforever-launcher.exe`. Select your own New Vegas and Fallout 4 installations, enable F4PAPORT, and click **Prepare F4PAPORT**. For v0.1, wait for **Installed: /3**, then click **Play**. Prepare generates the armor resources locally; the ZIP does not include game files.

## Goodsprings

| Enter | Run | Exit |
| :---: | :---: | :---: |
| <img src="https://raw.githubusercontent.com/koijoisinginju/Fallout-4-PA-PORT/3f982003f932036be9a103729a6fa635bd3a5c2c/enter.gif" width="240" alt="The Courier in a Vault 21 jumpsuit enters the armor in Goodsprings"> | <img src="https://raw.githubusercontent.com/koijoisinginju/Fallout-4-PA-PORT/3f982003f932036be9a103729a6fa635bd3a5c2c/run.gif" width="240" alt="Running in power armor through Goodsprings"> | <img src="https://raw.githubusercontent.com/koijoisinginju/Fallout-4-PA-PORT/3f982003f932036be9a103729a6fa635bd3a5c2c/exit.gif" width="240" alt="The Courier steps out of the armor"> |

## Getting started with the older default branch

These steps and **Installed: /2** apply only to the older `f4paport` branch, not the v0.1 download above.

1. Install your own copies of *Fallout: New Vegas* and *Fallout 4*.
2. [Build the project on Windows](#building-from-source) and open `nvforever-launcher.exe` in the output folder.
3. Use **Browse…** to select the New Vegas folder on the **GAME FOLDER** tab and the Fallout 4 folder on the **F4PAPORT** tab. Choose the folders that contain `Data`.
4. Check **Enable F4PAPORT** and click **Prepare F4PAPORT**. Wait for **Installed: /2**.
5. Click **Play** to start. If this profile already has a save, choose **Continue** or **Main menu** instead. If you load an older save, use a copy.

**Prepare** creates the resources locally from your installations. [Game files](LEGAL.md#no-game-files-distributed) are not included.

## Using a frame

- **Spawn:** Stand on dry, level ground with room ahead. Press the backquote key to open the console and enter `f4paspawn`.
- **Enter:** Close the console, approach the frame and press **Activate** (default **E**) while facing it.
- **Exit:** Stand on the ground, look away from other interactive objects and hold **Activate** for at least half a second.
- **Visibility:** `f4painvisframe` hides or shows the frame without removing it.
- **Remove:** Open the console, click the empty frame you spawned, confirm its ID and enter `f4padespawn`.

## Building from source

This repository includes NVForever v0.9.0 with the port already applied.

- **Build:** Windows x64, Python 3.12 x64, stable Rust (MSVC x64), Visual Studio C++ Build Tools and a Windows SDK.
- **Prepare:** Blender 5.3 x64 and Pillow. The commands below install Pillow.

Open PowerShell at the root of the extracted source ZIP, or at the root of your checkout if you are building the older default branch. Choose a writable location outside the checkout. The build script creates the output folder (`C:\F4P\app` below), so it must not already exist.

```powershell
python -B tools/f4paport-import/upstream_inputs.py
python -m pip install -r tools/f4paport-import/requirements.txt
python -B tools/f4paport-import/build_windows.py --shared-target --output C:\F4P\app
```

The scripts download the required build inputs and converters. If auto-detection fails, select Blender and the Python installation with Pillow under **F4PAPORT**, then click **Save tool paths**.

## Roadmap

- More movement, combat and grip animations in first and third person.

## Credits and licence

This port builds on the NVForever team’s open-source engine and uses the same [GPL-3.0-or-later licence](LICENSE). Contributors follow NVForever’s [clean-room guidelines](CONTRIBUTING.md#clean-room-rules).
