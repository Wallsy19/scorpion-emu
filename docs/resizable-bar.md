# Resizable BAR on RTX 20 and GTX 16 cards without flashing the BIOS

**It works, and it is a program of its own now: [Scorpion's Rebar](https://github.com/Wallsy19/scorpions-rebar).** Its page says
which cards are confirmed, what it needs and how to use it. This page is about what the window
does for the emulator: on our test PC (RTX 2060 6 GB) **it did not raise the frame rate**.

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

With Resizable BAR the window covers the whole card, and the emulator can write game data
straight into the card's memory. It does not add memory: a 6 GB card stays a 6 GB card.

## What it gave (2026-12-16)

RTX 2060 6 GB, Windows 11, driver 610.47, an 8 GB window; the same spots by day and by night,
against four runs in Windows 10 without it. Milliseconds a frame, less is better:

| | Without | `VICTORY_SEND_BAR=1` | and `VICTORY_WINDOWS_BAR_MB=1024` |
| --- | --- | --- | --- |
| Day, 4,500-6,000 objects | 99 | 109 | 122 |
| Day, 6,000-7,500 objects | 110 | 118 | 133 |
| Night, 6,000-7,500 objects | 151 | 149 | 192 |
| Bringing the card's copies up to date | 2.1-2.5 | 0.4 | 0.4 |

Runs with nothing changed differ by up to 14%, so the first setting is no real difference. The
second is slower: the card then held 5.7 GB of a budget of 5.2. One run of about four minutes
each. Both settings stay off by default.

## Two ways to get there

| | Flash a modified BIOS (the original idea) | Our idea: a small boot loader |
| --- | --- | --- |
| Who | [NvStrapsReBar](https://github.com/terminatorul/NvStrapsReBar), built on [ReBarUEFI](https://github.com/xCuri0/ReBarUEFI) | Scorpion EMU |
| What changes | The motherboard's BIOS/UEFI image, flashed with an added driver | Nothing is flashed. Some BIOS settings still have to be changed |
| State | Released, with reports from many owners of RTX 20 and GTX 16 cards | Works on one RTX 2060 in Windows 10 and 11; other cards wait for reports |
| To undo | Flash the original BIOS again | Start the PC without the loader: the card forgets the setting at power-off |
| Main risk | A failed flash can stop the board from starting | Windows may not start through the loader until it is removed |

We did not write NvStrapsReBar or ReBarUEFI and cannot support them. Follow their own
instructions and warnings.

## How the loader works

1. The PC starts a small program from a USB stick, or from a small boot partition,
   before Windows ([Scorpion's Rebar](https://github.com/Wallsy19/scorpions-rebar)).
2. It switches on a register of the card that makes it offer windows as big as its memory, the
   way [geforce-bar1-resize](https://github.com/noon-at-cgn/geforce-bar1-resize) found
   for Linux, and sets the size through the card's own Resizable BAR capability. The card
   forgets both at power-off, so this runs at each start.
3. It moves the enlarged window, and the card's other windows that share the slot's
   address range, above 4 GB, and the PCIe bridge and the boot screen's address with them.
4. It starts Windows, and NVIDIA's driver takes the window as it is.

NvStrapsReBar runs inside the BIOS, before the addresses are handed out. A loader runs
after that and has to move them itself; that was the hard part.

## What it needs

- An NVIDIA Turing card: RTX 20 or GTX 16 series (NvStrapsReBar covers both).
- A motherboard with UEFI and a setting called **Above 4G Decoding**, turned on.
- A **Windows that starts in UEFI mode**. One installed in Legacy mode has to be
  converted first (Microsoft's `mbr2gpt`), with a backup made beforehand. Our test used a
  separate Windows 11 in a file of its own, so the PC's own Windows was not touched. CSM
  could stay on in that test.
- **Secure Boot off**, because the loader would not be signed. That removes a
  protection against boot malware, and some online games refuse to start without it.
- If the drive uses BitLocker, its recovery key at hand: these changes can make
  Windows ask for it.
- A way for the emulator to use the window. Two exist, and it checks both at start
  and writes them to its log:
  - Direct3D 12's GPU upload heaps, on Windows 11 24H2 or newer
    (`card memory the CPU maps`).
  - NVIDIA's own interface (NVAPI), on Windows 10 too, since driver 465
    (`card memory the CPU maps through NVAPI`). It takes only buffers the card reads,
    and only with `VICTORY_NVAPI_VIDMEM=1`. On an RTX 2060 under Windows 10 without
    Resizable BAR it offers 224 MB, 208 MB of it free; with the 8 GB window 8160 MB, in
    Windows 10 and 11.

## What we found

- With the 8 GB window, NVIDIA's driver (610.47) offers GPU upload heaps on an RTX 2060.
  Without it, the same Windows 11 says no.
- The card takes the new size without a restart, after the BIOS has started it. Until a
  driver runs, it still gives out only its first 256 MB.
- The slot's bridge has to go on passing the old VGA addresses. If it does not, Windows 11
  finds no arrangement for the card and stops it with Code 12.

## What we do not know yet

- Whether a card with more memory, where the second setting has room, gains from it.
- Whether it holds in long sessions and after sleep, and on other cards and boards. In
  [NvStrapsReBar's list of working cards](https://github.com/terminatorul/NvStrapsReBar/issues/1)
  several RTX 2060 6 GB owners got the whole card, one stopped at 2 GB and one at 1 GB.
- What the NVAPI route gives in Windows 10: it has not been tried in the game.

If you know the answer to one of these, tell us in
[Discussions](https://github.com/Wallsy19/scorpion-emu/discussions).

## Credits

The register the loader uses was found by
[geforce-bar1-resize](https://github.com/noon-at-cgn/geforce-bar1-resize) (MIT). The idea, and
the older route through the card's straps, come from
[NvStrapsReBar](https://github.com/terminatorul/NvStrapsReBar) and the people it
credits, on top of [ReBarUEFI](https://github.com/xCuri0/ReBarUEFI). All are under the
MIT licence. No code of theirs is in this repository.
