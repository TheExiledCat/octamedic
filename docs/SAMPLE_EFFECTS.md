# OctaMED sample editor effects

How Echo, Filter, Boost and Noise behave in OctaMED v4.

These were worked out by reading the disassembly of the v4 program. They have not
been checked against its output on test samples.

## Common rules

- Each effect works on the selected range and changes the sample in place. The
  sample never gets longer.
- Samples are signed 8-bit, -128 to 127.
- Divisions are whole numbers, rounded toward zero (Echo rounds down).
- In the formulas, `x[i]` is the sample at position `i`.
- Ranges are written as in the sample editor's code and Rust: `start..end`
  includes `start` but not `end`, so the last position in it is `end - 1`.

## Filter

Smooths the sound by pulling each sample toward its two neighbours.

| Parameter | Meaning | Default |
|---|---|---|
| Averaging (`a`) | Strength: the weight of each neighbour. The sample itself has a fixed weight of 32. | 16 |
| Distance (`d`) | How far away the neighbours are. 1 means directly next to the sample. | 1 |

The OctaMED 5 manual gives both a range of 1 to 128.

For `i` in `start + d..end - d`:

```
x[i] = (32 * x[i] + a * (x[i - d] + x[i + d])) / (32 + 2 * a)
```

The work goes from left to right, so `x[i - d]` has already been filtered.

## Boost

The opposite of Filter: pushes each sample away from its two neighbours, which
makes the sound brighter. It has the same parameters.

For `i` in `start + 1..end - d`:

```
x[i] = ((32 + 2 * a) * x[i] - a * (x[i - d] + x[i + d])) / 32
```

then clip.

- `x[i - d]` has already been boosted. With a Distance of 1, an Averaging of
  about 32 or more tends to run away into clipping.
- It starts at `start + 1`, not `start + d`, so with a larger Distance it reads
  samples from before the range.
- Boost after Filter does not give back the original sample.

### What Averaging does

A sample at 60 with both neighbours at 20:

| Averaging | Filter | Boost |
|---|---|---|
| 1 | 57 | 62 |
| 16 | 40 (halfway to the neighbours) | 100 (gap doubled) |
| 128 | 24 | 127 (clipped from 380) |

Boost grows evenly with Averaging. Filter does not: most of its change happens at
low values.

## Noise

Adds a random value to each sample.

| Parameter | Meaning | Default |
|---|---|---|
| Level (`L`) | Largest amount added or removed. 1 to 127 according to the manual. | 20 |

For `i` in `start..end - 1` (the range's last sample is left alone):

```
x[i] = x[i] + (seed * L) / 32768
```

then clip. `seed` is a signed 16-bit number. It starts as the screen's video beam
position shifted left by 8, and after each sample becomes the low 16 bits of:

```
beam_position * ((seed * memory_address_of_sample + 0xDDD5) % 0x5AB0)
```

The result differs on every run, so any random number generator is a fair
replacement.

## Echo

| Parameter | Meaning | Default |
|---|---|---|
| RATE | Delay between echoes, in samples. | 400 |
| N | Number of echoes. | 2 |
| DECR | How much each echo fades. 0 fades automatically. | 0 |

Each echo `k` (1, 2, 3, ...) has a multiplier:

```
g(k) = 1 - k * DECR / 256     when DECR is above 0
g(k) = 1 - k / (N + 1)        when DECR is 0
```

The multipliers compound: echo `k` sits `k * RATE` samples after the sound, at a
volume of `g(1) * g(2) * ... * g(k)`.

| Setting | Echo 1 | Echo 2 | Echo 3 |
|---|---|---|---|
| N = 3, DECR = 0 | 75% | 37.5% | 9% |
| N = 3, DECR = 32 | 87.5% | 66% | 41% |

- No more echoes are added once a multiplier reaches zero.
- Echoes past the end of the range are cut off. Enlarge the buffer first to make
  room for them.

The program does this in `N` passes, keeping a copy of the previous pass:

```
copy = x[start..end]
for k in 1..=N, while g(k) > 0 and start + k * RATE < end - 1:
    for i from 0 while start + k * RATE + i < end:
        y = clip(x[start + k * RATE + i] + copy[i] * g(k))
        x[start + k * RATE + i] = y
        copy[i] = y
```

`g(k)` is held as a fraction of 16384.

## Clipping

| Effect | Limits |
|---|---|
| Boost, Noise | -128 to 127, or -64 to 63 in 5 to 8 channel mode |
| Echo | -128 to 127 in every mode |
| Filter | None needed: the result stays between the values it averages |
