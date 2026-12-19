# F4PAPORT: console commands and armor IDs

After **Prepare F4PAPORT** reports `Installed: /3`, click **Play**. In game, press the backquote key to open the console.

| Command | What it does |
| --- | --- |
| `help f4pa` | Show the main F4PAPORT commands. |
| `f4paspawn` | Place a power armor frame ahead. Stand on clear, level ground. |
| `f4palist` | List the parts available in your installed catalog and their exact keys. |
| `f4paadd <key>` | Add one part in full condition to your armor inventory. No quantity or batch syntax. |
| `f4painvisframe` | Toggle the frame model without removing it. |
| `f4padespawn` | Remove a frame you spawned. Empty it, select it by clicking it in the open console, then run the command without arguments. |

For example:

```text
f4paadd fallout4.esm:154ABF
f4paadd dlcrobot.esm:00C57B
```

Close the console, face the frame and press **E**. Select **Frame inventory** to move parts into the frame. Adding a part to an occupied slot swaps the old part back to your inventory. Choose **Enter** to get in. To get out, stand on the ground, look away from other interactable objects and hold **E** for at least half a second.

## Armor IDs

Use the entire key as printed. The format is `plugin:LOCALHEX`, with `+plugin:LOCALHEX` for a variant when present. These are F4PAPORT keys, not New Vegas load-order FormIDs. Do not add load-order prefixes or pass these keys to `player.additem`.

The list below covers 94 parts across 17 catalog entries. DLC and Creation Club entries depend on the content available to Prepare. If a key is absent, use `f4palist` to check your installation. Tesla T-60 has three unique parts (torso and both arms); De-Capitalist is a helmet only.

### T-45

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `fallout4.esm:154ABF` |
| Torso | `fallout4.esm:154AC2` |
| Left arm | `fallout4.esm:154ABD` |
| Right arm | `fallout4.esm:154ABE` |
| Left leg | `fallout4.esm:154AC0` |
| Right leg | `fallout4.esm:154AC1` |

### T-51

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `fallout4.esm:140C4E` |
| Torso | `fallout4.esm:140C51` |
| Left arm | `fallout4.esm:140C4C` |
| Right arm | `fallout4.esm:140C4D` |
| Left leg | `fallout4.esm:140C4F` |
| Right leg | `fallout4.esm:140C50` |

### T-60

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `fallout4.esm:140C4A` |
| Torso | `fallout4.esm:140C42` |
| Left arm | `fallout4.esm:140C3D` |
| Right arm | `fallout4.esm:140C45` |
| Left leg | `fallout4.esm:140C49` |
| Right leg | `fallout4.esm:140C3F` |

### X-01

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `fallout4.esm:154AC5` |
| Torso | `fallout4.esm:154AC8` |
| Left arm | `fallout4.esm:154AC3` |
| Right arm | `fallout4.esm:154AC4` |
| Left leg | `fallout4.esm:154AC6` |
| Right leg | `fallout4.esm:154AC7` |

### Raider

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `fallout4.esm:140C54` |
| Torso | `fallout4.esm:140C57` |
| Left arm | `fallout4.esm:140C52` |
| Right arm | `fallout4.esm:140C53` |
| Left leg | `fallout4.esm:140C55` |
| Right leg | `fallout4.esm:140C56` |

### Overboss

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `dlcnukaworld.esm:00DC29` |
| Torso | `dlcnukaworld.esm:00DC2B` |
| Left arm | `dlcnukaworld.esm:00DC27` |
| Right arm | `dlcnukaworld.esm:00DC28` |
| Left leg | `dlcnukaworld.esm:00DC2C` |
| Right leg | `dlcnukaworld.esm:00DC2A` |

### T-51 Vim Red

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `dlccoast.esm:043C76+dlccoast.esm:043C70` |
| Torso | `dlccoast.esm:043C79+dlccoast.esm:043C70` |
| Left arm | `dlccoast.esm:043C74+dlccoast.esm:043C70` |
| Right arm | `dlccoast.esm:043C75+dlccoast.esm:043C70` |
| Left leg | `dlccoast.esm:043C77+dlccoast.esm:043C70` |
| Right leg | `dlccoast.esm:043C78+dlccoast.esm:043C70` |

### T-51 Vim Green

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `dlccoast.esm:043C7C+dlccoast.esm:043C71` |
| Torso | `dlccoast.esm:043C7F+dlccoast.esm:043C71` |
| Left arm | `dlccoast.esm:043C7A+dlccoast.esm:043C71` |
| Right arm | `dlccoast.esm:043C7B+dlccoast.esm:043C71` |
| Left leg | `dlccoast.esm:043C7D+dlccoast.esm:043C71` |
| Right leg | `dlccoast.esm:043C7E+dlccoast.esm:043C71` |

### T-51 Nuka-Cola

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `dlcnukaworld.esm:011515+dlcnukaworld.esm:01152A` |
| Torso | `dlcnukaworld.esm:01151B+dlcnukaworld.esm:01152A` |
| Left arm | `dlcnukaworld.esm:011511+dlcnukaworld.esm:01152A` |
| Right arm | `dlcnukaworld.esm:011513+dlcnukaworld.esm:01152A` |
| Left leg | `dlcnukaworld.esm:011517+dlcnukaworld.esm:01152A` |
| Right leg | `dlcnukaworld.esm:011519+dlcnukaworld.esm:01152A` |

### X-01 Quantum

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `dlcnukaworld.esm:040CFC+dlcnukaworld.esm:0417E8` |
| Torso | `dlcnukaworld.esm:040CFF+dlcnukaworld.esm:0417E8` |
| Left arm | `dlcnukaworld.esm:040CFA+dlcnukaworld.esm:0417E8` |
| Right arm | `dlcnukaworld.esm:040CFB+dlcnukaworld.esm:0417E8` |
| Left leg | `dlcnukaworld.esm:040CFD+dlcnukaworld.esm:0417E8` |
| Right leg | `dlcnukaworld.esm:040CFE+dlcnukaworld.esm:0417E8` |

### T-51 Abraxo

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `dlcworkshop02.esm:000B63+dlcworkshop02.esm:000B79` |
| Torso | `dlcworkshop02.esm:000B69+dlcworkshop02.esm:000B79` |
| Left arm | `dlcworkshop02.esm:000B5F+dlcworkshop02.esm:000B79` |
| Right arm | `dlcworkshop02.esm:000B61+dlcworkshop02.esm:000B79` |
| Left leg | `dlcworkshop02.esm:000B65+dlcworkshop02.esm:000B79` |
| Right leg | `dlcworkshop02.esm:000B67+dlcworkshop02.esm:000B79` |

### T-51 Sugar Bombs

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `dlcworkshop02.esm:000B64+dlcworkshop02.esm:000B7A` |
| Torso | `dlcworkshop02.esm:000B6A+dlcworkshop02.esm:000B7A` |
| Left arm | `dlcworkshop02.esm:000B60+dlcworkshop02.esm:000B7A` |
| Right arm | `dlcworkshop02.esm:000B62+dlcworkshop02.esm:000B7A` |
| Left leg | `dlcworkshop02.esm:000B66+dlcworkshop02.esm:000B7A` |
| Right leg | `dlcworkshop02.esm:000B68+dlcworkshop02.esm:000B7A` |

### X-01 Enclave

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `fallout4.esm:24A3FE+fallout4.esm:24A402` |
| Torso | `fallout4.esm:24A401+fallout4.esm:24A402` |
| Left arm | `fallout4.esm:24A3FC+fallout4.esm:24A402` |
| Right arm | `fallout4.esm:24A3FD+fallout4.esm:24A402` |
| Left leg | `fallout4.esm:24A3FF+fallout4.esm:24A402` |
| Right leg | `fallout4.esm:24A400+fallout4.esm:24A402` |

### Hellfire

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `ccbgsfo4044-hellfirepowerarmor.esl:000805` |
| Torso | `ccbgsfo4044-hellfirepowerarmor.esl:000803` |
| Left arm | `ccbgsfo4044-hellfirepowerarmor.esl:000800` |
| Right arm | `ccbgsfo4044-hellfirepowerarmor.esl:000802` |
| Left leg | `ccbgsfo4044-hellfirepowerarmor.esl:000804` |
| Right leg | `ccbgsfo4044-hellfirepowerarmor.esl:000801` |

### X-02

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `ccbgsfo4115-x02.esl:000806` |
| Torso | `ccbgsfo4115-x02.esl:000807` |
| Left arm | `ccbgsfo4115-x02.esl:00080A` |
| Right arm | `ccbgsfo4115-x02.esl:000805` |
| Left leg | `ccbgsfo4115-x02.esl:000809` |
| Right leg | `ccbgsfo4115-x02.esl:000808` |

### T-60 Tesla

| Part | ID for `f4paadd` |
| --- | --- |
| Torso | `dlcrobot.esm:00C57B` |
| Left arm | `dlcrobot.esm:00C576` |
| Right arm | `dlcrobot.esm:00C57A` |

### De-Capitalist

| Part | ID for `f4paadd` |
| --- | --- |
| Helmet | `ccfsvfo4007-halloween.esl:000233` |

