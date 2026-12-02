# Calling the title's script functions

*Notes from the work measured on 2026-11-30.*

The game exposes useful operations as script functions and natives, but those
functions belong to its own virtual machine. Calling them as ordinary native
functions skips the VM's thread state, argument stack, and allocator context.
This implementation enters through the engine's `script_call` path and keeps
the call opt-in while the observed behavior is still narrow.

The work is in `victory-hle`: `scriptvm.rs` observes and enters the VM,
`vehspawn.rs` builds one vehicle task call, and `moneycall.rs` experiments
with the cash effect. The descriptions below record what ran, what was
checked before writing, and what remains unproven.

## Where a call may run

The script manager updates script programs once per frame. Its current script
thread is available through title TLS. Ordinary engine entries into
`script_call` provide a useful place to observe that thread and remember the
program pointers the engine has already used.

The important boundary is an entry where the thread's nesting count is zero.
That is the idle-entry safe point: the VM is not in the middle of a script
frame, so an injected call does not borrow a live frame's arguments or locals.
Vehicle and money requests wait for such an entry. A queued vehicle request
expires if no idle entry arrives soon; a task already in flight prevents a
second vehicle request from being launched.

`script_call` saves and restores the VM stack top and title TLS around its
interpreter work. It is therefore re-entrant at an idle entry, but an injected
call itself enters the same hook. A thread-local guard marks that interval.
The hook still observes the entry, but the guard and nonzero nesting count
prevent it from recursively launching another request. The diagnostic pure
function probe is also bounded and spaced out; it does not run arbitrary
programs or accept an unobserved program pointer.

The first probe exposed a less obvious state detail. After a call during
loading, `script_call` returned with the thread state byte set to 2. The title
crashed about 1.3 seconds later. The initial check compared nesting and stack
but had missed that byte. The fix records it before the injected call and
restores it afterward, as the vehicle and money paths do. The probe now also
waits five minutes after hook installation for the game to finish loading.
This is based on the observed crash during the 2026-11-30 run, not a claim
that every possible call state has been characterised.

## Heap and object lifetime

Pooled script task objects are valid in heaps 1 and 2. Calling a task native
without the right heap can appear to enter the VM and still fail when the
engine allocates or later resolves its task object. `under_heap_2` uses the
engine's own enter/leave pair to select heap 2 around both the call and the
task pin operation. The leave half runs after the operation, restoring the
previous heap context.

An asynchronous native returns a task handle, not a completed entity. The
vehicle path pins that task into the engine's strong handle table before
polling it on later idle entries. It reads task status while the handle is
held, then unpins once the task reaches a terminal state or becomes
unreadable. Without that pin, garbage collection could reclaim an object
while the host still polls its address.

## Program-relative script code

A script function reference is a pair: an offset and the program pointer
whose code owns that offset. The offset is not a global address. Script task
type tokens also resolve in a program's type table. An early stage-three
vehicle call reused a token taken from another program. It crashed inside the
VM even though the function offset and arguments looked plausible. The
vehicle wrapper now uses the vehicle task type token from the same program
that owns the wrapper. This program-relative pairing is essential; an integer
that looks like a valid token in one program is not interchangeable with
another program's token.

The source program is checked before use, and the wrapper is placed in its
committed, writable zero tail. The code scans past the last nonzero byte,
leaves a gap, aligns the destination, verifies the entire destination is
zero and writable, copies the wrapper, then reads it back to confirm the
placement. Calls fail closed if the program identity, expected source
instructions, or placed code no longer match. This avoids overwriting live
script code or data and keeps the function offset meaningful to that program.

## Vehicle route

The title already has a script wrapper that creates a ped and returns its
asynchronous task. The vehicle route adapts that engine wrapper: it keeps the
established call shape, replaces the task type with the vehicle task type
from the same program, and selects the vehicle creation native. It supplies
the native's 96-byte argument block using the player's current position and
the selected model key.

The route is based on the approach described by the
[scripthook-vi project](https://github.com/modpapi/scripthook-vi),
particularly `docs/TRAINER.md`, section 5. That description explains running
the operation through the title's own script machinery. This implementation
was written from the description; none of that project's code is used.
Native facts are credited to its NativeDB data, licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

The feature is opt-in with `VICTORY_SCRIPT_VEHICLE=1`. The Scorpion menu
provides a model key through a user-supplied `vehicles.tsv` in the configured
home folder; no vehicle list is shipped. The request is consumed by the
spawner at an idle entry. The environment variable
`VICTORY_SCRIPT_VEHICLE_STAGE` can limit the wrapper for diagnosis: stages
one and two check entry/return and task construction, while later stages
exercise the full creation call.

The measured sequence matters. Stage one returned cleanly. A stage-three
attempt using a token from another program terminated the process in the
call. After correcting the token's program ownership and running under heap
2, the task status advanced from 3 to 5 in about 0.9 seconds. The vehicle
appeared about five metres from the player, and the game kept running. The
vehicle remains inert until something touches it. The entity reference read
from the task result is zero, so the code does not yet have a reliable
entity handle to activate or inspect the vehicle.

## Money route and current limits

The money experiment is separately opt-in with `VICTORY_SCRIPT_MONEY=1`.
Its request is a bounded decimal amount from one through ten million in
`money-ask.txt` under the configured home folder. The title's own cash
function grants a fixed 250,000 per call, so the request is translated into
one or more calls. The feature captures a candidate receiver from an engine
call and checks that its object shape is readable before attempting use.

That candidate was the wrong object class. The VM call ran cleanly under
heap 2, but the account balance did not change. Money is therefore not
working and is marked Coming in the menu. The current validation proves only
that the pointer is readable and has expected neighboring fields; it does
not prove the receiver is the cash cheat object. No stronger claim should be
made until a correct receiver is identified and tested in game.

The vehicle feature is also experimental. Successful task completion and a
visible vehicle are useful evidence, but the inert state and zero entity
reference are unresolved. The current results do not establish reliable
vehicle behavior across builds, and the build-specific hook refuses to
install if its expected entry differs. Addresses used by the implementation
are build-specific, as documented in source comments.

## Evidence and next checks

The findings here come from the module notes and runs dated 2026-11-30 on an
RTX 2060 PC. They establish a working idle-entry call path, heap selection,
and a vehicle task that completed in that run. They do not establish that
the memory layout or script program identities will remain the same in a
different build.

The useful next vehicle check is to determine why touching makes the spawned
vehicle active and whether the task result can yield a usable entity
reference. For money, the next step is finding and validating the correct
object class before any further balance call. Until then, keep money off and
vehicle spawning opt-in.

The implementation and safeguards live in
[`scriptvm.rs`](../crates/victory-hle/src/scriptvm.rs),
[`vehspawn.rs`](../crates/victory-hle/src/vehspawn.rs), and
[`moneycall.rs`](../crates/victory-hle/src/moneycall.rs).
