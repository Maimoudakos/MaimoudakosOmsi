# Driving another player's bus

One player lends the bus they drive to another ("Let them drive my bus", or "Ask to drive their bus", on the
player's page of the [player list](MULTIPLAYER.md#player-list-and-moderation)). This page says what works in
any bus, what does not, and how to test a bus.

## How it works

The owner's game goes on running the bus: its physics, its scripts, its passengers. The driver's game sends the
pedals, the wheel and the names of the switches worked, 60 times a second, and shows the bus as the owner's
game tells of it. So a bus needs nothing of its own for this. What a switch does, which gearbox the bus has and
how its doors work is decided by the bus's own files in the owner's game, as when the owner drives.

Both players need the same bus: the same file, with the same scripts. A bus that is missing, could not be read
or differs is shown by a box or another bus, and its wheel cannot be taken.

## Views of the bus you drive

| Key in OMSI's own file | View |
| --- | --- |
| F1 | The driver's seat |
| F2 | The passenger cameras (from outside if the bus has none) |
| F3 | Round the bus from outside: the mouse turns it, the mouse wheel moves it, Ctrl and the wheel zoom |
| F4 | The free camera over the map, which begins at the bus |
| Left and right arrow | The previous and the next camera of the seat or of the passengers |
| Space | Straight ahead, and the standard camera |
| Insert, Home | The timetable's and the ticket desk's camera, if the bus has them |

The keys are those of your `keyboard.cfg` and of the game's shortcuts, the cinematic camera's too, and a
controller's buttons for the same actions work as well. Your own bus keeps the views you left it with.

## What does not work in a borrowed bus

- Touch screens made with `[htmltexture]`, and selling tickets and giving change at the desk.
- The seat position, field of view and mirrors you set up for that bus in your own game. Its own files count.
- Switches clicked from the outside view. (The passenger view and the seat work.)
- A switch whose name is longer than 80 characters. The click does nothing.
- Force feedback has the centring, the damping and the engine. Kerbs, road bumps and the pull of a fast turn are
  missing, as they come from the physics in the owner's game.
- The pantograph key of a rail vehicle.
- VR has not been tested.
- AI traffic and passengers are made round each player's own bus. Far from the owner's bus there may be none.
- A wheel, pedal or needle moves on the screen only when the owner's game has answered, so it is late by the time
  the connection takes there and back.

## Testing a bus

Checked in the game by players before this page was written: S 315 UL (manual), S 315 Automatik, MAN NG272 GN92
(articulated). For every other bus the automatic tests only say that nothing depends on a particular bus; they do
not say that the bus works.

Pick at least one bus from each line, and have both players use identical files:

| Kind | Why | Look at |
| --- | --- | --- |
| Solid bus, automatic | The simplest | D, N and R; kickdown; retarder; bus stop brake |
| Solid bus, manual | Clutch and gear lever | Starting off, each gear, stalling, reverse |
| Articulated bus | A second part with its own doors, cameras and lamps | Rear doors, the passenger cameras of the rear part, the joint in a tight turn |
| Bus with a modern dashboard | Displays and many small buttons | Each button lights up and stays as in the owner's game |
| Older bus with levers and knobs | Switches that are dragged, or held | Heater and light knobs, a switch held for two seconds |
| Double-decker | Cameras on two floors | F2 and the arrows on both floors, F3 |
| Bus whose door keys are momentary | Press and release count separately | Ten quick taps, ten long presses |
| Bus without passenger or timetable cameras | Nothing to switch to | F2 shows it from outside; a message for the timetable camera |

For each bus, with the owner (A) watching beside the driver (B):

1. **Take over.** B sits in the driver's seat. A cannot drive meanwhile.
2. **Start.** Electrics, engine, gear, parking brake, doors, all with the mouse and again with the keys.
3. **Switches.** Click each switch of the dashboard ten times at a normal pace. Count what A sees: ten presses, none
   stuck, none twice. Tap the high beam flash: it goes out again.
4. **Steering.** Five minutes: hold the middle, small corrections, quick left and right, full lock at walking pace.
   Two turns of the wheel to each side, slowly: the one on the screen never spins back at the end of a turn.
   Once with the keys alone, and once with a controller plugged in but not touched, and once with a steering wheel.
5. **Views.** F1, F2, F3, F4 and F1 again, while driving and while standing. Each shows the bus B drives. Turn and
   zoom in each. The mirrors are right.
6. **Both at once.** A takes B's bus too. Repeat 3 to 5 for a minute each.
7. **End.** A takes the bus back while a switch is held and the throttle is down: the switch is let go and the bus
   brakes. Then B leaves a second ride by themselves. The own bus of each has the views it was left with.
8. **Normal driving.** Drive the same bus alone for a minute: steering, switches and views as ever.

Write down for each bus: its file and version, both players' ping, keys or controller, and the first step that
failed. The logs of both games from that time say more than a description.
