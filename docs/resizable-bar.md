# Resizable BAR on RTX 20 cards without flashing the BIOS

**Status, 2026-12-16: an idea we have worked through, not a finished tool.** Nothing
is built yet and there is nothing to try. This page says what we found, how it would
work, what it would need, and where the original idea comes from.

> **Optional, and at your own risk.** You do not need any of this to play, and the
> emulator runs the same without it. Changing firmware settings, starting an
> unsigned boot loader or flashing a modified BIOS can leave a PC that does not
> start, and can cost you data or your warranty. If you try any of it, now or
> later, you do so at your own discretion. Back up your files first. We cannot
> repair a PC for you.

## Why it matters here

The processor normally sees only 256 MB of an RTX 2060's memory at a time, through a
window called BAR1. On our test PC 229 MB of it was already in use. So the emulator
keeps the game's data in the PC's memory and copies it over, or lets the card read it
across the slower PCIe link.

With Resizable BAR the window covers the whole card. The emulator could then write
game data straight into the card's memory and skip many of those copies. How much
speed that would give on an RTX 20 card has not been measured.

## Two ways to get there

| | Flash a modified BIOS (the original idea) | Our idea: a small boot loader |
| --- | --- | --- |
| Who | [NvStrapsReBar](https://github.com/terminatorul/NvStrapsReBar), built on [ReBarUEFI](https://github.com/xCuri0/ReBarUEFI) | Scorpion EMU |
| What changes | The motherboard's BIOS/UEFI image, flashed with an added driver | Nothing is flashed. Some BIOS settings still have to be changed |
| State | Released, with reports from several RTX 2060 owners | Planned, not built |
| To undo | Flash the original BIOS again | Start the PC without the loader: the card forgets the setting at power-off |
| Main risk | A failed flash can stop the board from starting | Windows may not start through the loader until it is removed |

We did not write NvStrapsReBar or ReBarUEFI and cannot support them. Follow their own
instructions and warnings.

## How the loader would work

1. The PC starts a small program from a USB stick, or from a small boot partition,
   before Windows.
2. It sets the card's window size. These are the same settings NvStrapsReBar found
   and uses; the card loses them at every power-off, so this runs at each start.
3. It moves the enlarged window above 4 GB and adjusts the PCIe bridge and the boot
   screen's address to match.
4. It starts Windows as usual.

The third step is the hard one. NvStrapsReBar runs inside the BIOS, before the
addresses are handed out. A loader runs after that and has to move them itself. We
know of nobody who has published a working version of this. Our first step would be a
version that only reads the layout and changes nothing.

## What it would need

- An NVIDIA Turing card: RTX 20 series. (NvStrapsReBar also covers the GTX 16
  series, but those cards cannot run this emulator.)
- A motherboard with UEFI and a setting called **Above 4G Decoding**, turned on.
- **CSM / Legacy boot off**, so Windows starts in UEFI mode from a GPT disk. A Windows
  installed in Legacy mode has to be converted first (Microsoft's `mbr2gpt`), with a
  backup made beforehand.
- **Secure Boot off**, because the loader would not be signed. That removes a
  protection against boot malware, and some online games refuse to start without it.
- If the drive uses BitLocker, its recovery key at hand: these changes can make
  Windows ask for it.
- **Windows 11 24H2 or newer**, for the Direct3D 12 feature that lets a program use
  the window (GPU upload heaps).
- An NVIDIA driver that offers that feature on the card. The emulator checks for it
  at start and writes the answer to its log: `card memory the CPU maps`.

## What we do not know yet

- Whether NVIDIA's driver offers GPU upload heaps on RTX 20 cards at all. Without
  them the larger window brings the emulator nothing.
- Whether the window can be moved safely after the BIOS has placed it.
- How large it gets. In
  [NvStrapsReBar's list of working cards](https://github.com/terminatorul/NvStrapsReBar/issues/1)
  several RTX 2060 6 GB owners got the whole card, one stopped at 2 GB and one at
  1 GB.

If you know the answer to one of these, tell us in
[Discussions](https://github.com/Wallsy19/scorpion-emu/discussions).

## Credits

The card's settings were found and first put to use by
[NvStrapsReBar](https://github.com/terminatorul/NvStrapsReBar) and the people it
credits, on top of [ReBarUEFI](https://github.com/xCuri0/ReBarUEFI). Both are under the
MIT licence. No code of theirs is in this repository.
