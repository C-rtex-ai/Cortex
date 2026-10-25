# apps/commercial/scripts/make-audio.mjs

- clamp01 · function · L12-L12 — clamp01 = (v)
- seg · function · L14-L24 — seg = (t, points)
- mulberry32 · function · L26-L32 — mulberry32 = (seed)
- addOsc · function · L34-L67 — addOsc = ( t0, dur, freq, gainFn, { pan = 0, harmonics = [[1, 1]], dest = dry } = {}, )
- addNoise · function · L69-L96 — addNoise = ( t0, dur, gainFn, { cutoffFn = () => 800, pan = 0, dest = dry, seed = 1234 } = {}, )
- pad · function · L120-L133 — pad = (t0, dur, freqs, env)
- tick · function · L202-L216 — tick = (t0, gain, pan)
- gate · function · L286-L292 — gate = (t)
- smootherstep · function · L382-L382 — smootherstep = (x)
