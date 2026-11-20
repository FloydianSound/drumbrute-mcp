'use strict';

(function initDrumBruteSynth(root) {
  let ctx = null;
  let preFilterBus = null;
  let steinerFilter = null;
  let wetGain = null;
  let dryGain = null;
  let masterGain = null;
  let warmthShaper = null;
  let limiter = null;
  let noiseBuffer = null;

  let enabled = false;
  let suspendTimer = null;
  let lastPatch = {};
  let activeOpenHat = null;
  let activeRevCymbal = null;

  const METALLIC_RATIOS = [1, 1.342, 1.627, 2.094, 2.518, 3.162];

  function clamp01(v, fallback = 0.5) {
    const n = Number(v);
    if (!Number.isFinite(n)) return fallback;
    return Math.min(1, Math.max(0, n));
  }

  function pVal(patch, key, fallback) {
    if (!patch || patch[key] === undefined) return fallback;
    return clamp01(patch[key], fallback);
  }

  function velGain(velocity) {
    const v = Math.min(127, Math.max(1, Number(velocity) || 100));
    return 0.25 + 0.75 * (v / 127);
  }

  function expGain(param, peak, tStart, dur) {
    const safePeak = Math.max(0.0005, peak);
    const tEnd = tStart + Math.max(0.012, dur);
    param.setValueAtTime(safePeak, tStart);
    param.exponentialRampToValueAtTime(0.0001, tEnd);
    param.setValueAtTime(0, tEnd + 0.002);
    return tEnd + 0.006;
  }

  function expFreq(param, startHz, endHz, tStart, dur) {
    const sHz = Math.max(20, startHz);
    const eHz = Math.max(20, endHz);
    const tEnd = tStart + Math.max(0.008, dur);
    param.setValueAtTime(sHz, tStart);
    param.exponentialRampToValueAtTime(eHz, tEnd);
    return tEnd;
  }

  function buildWarmthCurve() {
    const n = 1024;
    const curve = new Float32Array(n);
    for (let i = 0; i < n; i++) {
      const x = (i * 2) / (n - 1) - 1;
      curve[i] = Math.tanh(x * 1.15);
    }
    return curve;
  }

  function buildNoiseBuffer(audioCtx) {
    const len = Math.max(1, Math.floor(audioCtx.sampleRate * 2));
    const buf = audioCtx.createBuffer(1, len, audioCtx.sampleRate);
    const data = buf.getChannelData(0);
    for (let i = 0; i < len; i++) {
      data[i] = Math.random() * 2 - 1;
    }
    return buf;
  }

  function ensureContext() {
    if (ctx) return ctx;
    const AudioCtx = root.AudioContext || root.webkitAudioContext;
    if (!AudioCtx) return null;

    ctx = new AudioCtx();
    preFilterBus = ctx.createGain();
    preFilterBus.gain.value = 1;

    steinerFilter = ctx.createBiquadFilter();
    steinerFilter.type = 'lowpass';
    steinerFilter.frequency.value = 6000;
    steinerFilter.Q.value = 1.2;

    wetGain = ctx.createGain();
    wetGain.gain.value = 0;

    dryGain = ctx.createGain();
    dryGain.gain.value = 1;

    masterGain = ctx.createGain();
    masterGain.gain.value = 0;

    warmthShaper = ctx.createWaveShaper();
    warmthShaper.curve = buildWarmthCurve();
    warmthShaper.oversample = '2x';

    limiter = ctx.createDynamicsCompressor();
    limiter.threshold.value = -6;
    limiter.knee.value = 12;
    limiter.ratio.value = 4;
    limiter.attack.value = 0.002;
    limiter.release.value = 0.08;

    preFilterBus.connect(steinerFilter);
    steinerFilter.connect(wetGain);
    wetGain.connect(masterGain);

    preFilterBus.connect(dryGain);
    dryGain.connect(masterGain);

    masterGain.connect(warmthShaper);
    warmthShaper.connect(limiter);
    limiter.connect(ctx.destination);

    noiseBuffer = buildNoiseBuffer(ctx);
    return ctx;
  }

  function applyPatchSheet(patch) {
    if (patch) lastPatch = { ...lastPatch, ...patch };
    if (!ctx) return;

    const p = patch || lastPatch;
    const now = ctx.currentTime;
    const cutoff = pVal(p, 'filter.cutoff', 0.78);
    const resonance = pVal(p, 'filter.resonance', 0.2);
    const hpf = pVal(p, 'filter.hpf', 0) >= 0.5;
    const bypass = pVal(p, 'filter.bypass', 1) >= 0.5;
    const vol = pVal(p, 'master.volume', 0.8);

    steinerFilter.type = hpf ? 'highpass' : 'lowpass';
    const freqHz = 55 * Math.pow(18000 / 55, cutoff);
    const qVal = 0.7 + Math.pow(resonance, 1.8) * 17.3;
    steinerFilter.frequency.setTargetAtTime(freqHz, now, 0.012);
    steinerFilter.Q.setTargetAtTime(qVal, now, 0.012);

    dryGain.gain.setTargetAtTime(bypass ? 1 : 0, now, 0.012);
    wetGain.gain.setTargetAtTime(bypass ? 0 : 1, now, 0.012);

    const targetMaster = enabled ? vol * vol * 0.95 : 0;
    masterGain.gain.setTargetAtTime(targetMaster, now, 0.012);
  }

  function stopVoiceHandle(handle, now) {
    if (!handle) return;
    try {
      const cur = Math.max(0.0002, handle.gain.gain.value || 0.01);
      handle.gain.gain.cancelScheduledValues(now);
      handle.gain.gain.setValueAtTime(cur, now);
      handle.gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.012);
      handle.gain.gain.setValueAtTime(0, now + 0.015);
      handle.stopAll(now + 0.018);
    } catch (_) {}
  }

  function makeNoiseSource(t, stopAt) {
    const src = ctx.createBufferSource();
    src.buffer = noiseBuffer;
    src.loop = true;
    src.start(t);
    src.stop(stopAt);
    return src;
  }

  function spawnMetallicBank(baseHz, outNode, t, stopAt) {
    const bankGain = ctx.createGain();
    bankGain.gain.value = 1 / METALLIC_RATIOS.length;
    bankGain.connect(outNode);
    const oscs = METALLIC_RATIOS.map((ratio) => {
      const osc = ctx.createOscillator();
      osc.type = 'square';
      osc.frequency.setValueAtTime(Math.max(40, baseHz * ratio), t);
      osc.connect(bankGain);
      osc.start(t);
      osc.stop(stopAt);
      return osc;
    });
    return oscs;
  }

  function triggerKick1(t, vg, p) {
    const impact = pVal(p, 'kick1.impact', 0.5);
    const decay = pVal(p, 'kick1.decay', 0.5);
    const pitch = pVal(p, 'kick1.pitch', 0.5);
    const level = pVal(p, 'kick1.level', 0.78);
    const sweep = pVal(p, 'kick1.sweep', 0.5);

    const outLvl = Math.max(0.001, level * vg * 0.95);
    const baseHz = 36 + pitch * 42;
    const decSec = 0.14 + decay * 0.58;
    const sweepStartHz = baseHz + 70 + sweep * 260;
    const sweepTime = 0.018 + sweep * 0.065;

    const osc = ctx.createOscillator();
    osc.type = 'sine';
    expFreq(osc.frequency, sweepStartHz, baseHz, t, sweepTime);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, decSec);
    osc.connect(amp);
    amp.connect(preFilterBus);
    osc.start(t);
    osc.stop(stopAt);

    if (impact > 0.02) {
      const clickOsc = ctx.createOscillator();
      clickOsc.type = 'triangle';
      expFreq(clickOsc.frequency, 1400 + impact * 1600, 140, t, 0.014);
      const clickAmp = ctx.createGain();
      const clickStop = expGain(clickAmp.gain, impact * level * vg * 0.5, t, 0.016);
      clickOsc.connect(clickAmp);
      clickAmp.connect(preFilterBus);
      clickOsc.start(t);
      clickOsc.stop(clickStop);

      const nz = makeNoiseSource(t, t + 0.018);
      const hp = ctx.createBiquadFilter();
      hp.type = 'highpass';
      hp.frequency.setValueAtTime(1800, t);
      const nzAmp = ctx.createGain();
      expGain(nzAmp.gain, impact * level * vg * 0.28, t, 0.012);
      nz.connect(hp);
      hp.connect(nzAmp);
      nzAmp.connect(preFilterBus);
    }
  }

  function triggerKick2(t, vg, p) {
    const decay = pVal(p, 'kick2.decay', 0.5);
    const pitch = pVal(p, 'kick2.pitch', 0.5);
    const level = pVal(p, 'kick2.level', 0.78);

    const outLvl = Math.max(0.001, level * vg * 0.92);
    const baseHz = 34 + pitch * 40;
    const decSec = 0.16 + decay * 0.72;

    const osc = ctx.createOscillator();
    osc.type = 'sine';
    expFreq(osc.frequency, baseHz * 2.9, baseHz, t, 0.028);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, decSec);
    osc.connect(amp);
    amp.connect(preFilterBus);
    osc.start(t);
    osc.stop(stopAt);
  }

  function triggerSnare(t, vg, p) {
    const snapTone = pVal(p, 'snare.snap_tone', 0.5);
    const snapDecay = pVal(p, 'snare.snap_decay', 0.5);
    const snapLevel = pVal(p, 'snare.snap_level', 0.5);
    const drumTone = pVal(p, 'snare.drum_tone', 0.5);
    const level = pVal(p, 'snare.level', 0.78);

    const masterLvl = Math.max(0.001, level * vg);
    const shellHz = 135 + drumTone * 145;

    const tri = ctx.createOscillator();
    tri.type = 'triangle';
    expFreq(tri.frequency, shellHz * 1.45, shellHz, t, 0.045);

    const sin = ctx.createOscillator();
    sin.type = 'sine';
    expFreq(sin.frequency, shellHz * 0.9, shellHz * 0.68, t, 0.055);

    const bodyAmp = ctx.createGain();
    const bodyStop = expGain(bodyAmp.gain, masterLvl * 0.65, t, 0.11);
    tri.connect(bodyAmp);
    sin.connect(bodyAmp);
    bodyAmp.connect(preFilterBus);
    tri.start(t);
    sin.start(t);
    tri.stop(bodyStop);
    sin.stop(bodyStop);

    const snapDur = 0.06 + snapDecay * 0.34;
    const nzAmp = ctx.createGain();
    const nzStop = expGain(nzAmp.gain, Math.max(0.001, masterLvl * snapLevel * 0.85), t, snapDur);

    const bp = ctx.createBiquadFilter();
    bp.type = 'bandpass';
    bp.frequency.setValueAtTime(1100 + snapTone * 4400, t);
    bp.Q.setValueAtTime(0.85, t);

    const hp = ctx.createBiquadFilter();
    hp.type = 'highpass';
    hp.frequency.setValueAtTime(550 + snapTone * 1600, t);

    const nz = makeNoiseSource(t, nzStop);
    nz.connect(hp);
    hp.connect(bp);
    bp.connect(nzAmp);
    nzAmp.connect(preFilterBus);
  }

  function triggerClap(t, vg, p) {
    const decay = pVal(p, 'clap.decay', 0.5);
    const tone = pVal(p, 'clap.tone', 0.5);
    const level = pVal(p, 'clap.level', 0.78);

    const outLvl = Math.max(0.001, level * vg * 0.85);
    const tailDur = 0.10 + decay * 0.42;
    const stopAt = t + tailDur + 0.05;

    const bp = ctx.createBiquadFilter();
    bp.type = 'bandpass';
    bp.frequency.setValueAtTime(750 + tone * 2100, t);
    bp.Q.setValueAtTime(1.5, t);

    const amp = ctx.createGain();
    amp.gain.setValueAtTime(0.0001, t);
    [0, 0.011, 0.022].forEach((off) => {
      const b0 = t + off;
      amp.gain.setValueAtTime(outLvl, b0);
      amp.gain.exponentialRampToValueAtTime(Math.max(0.001, outLvl * 0.12), b0 + 0.009);
    });
    const tailStart = t + 0.032;
    amp.gain.setValueAtTime(Math.max(0.001, outLvl * 0.82), tailStart);
    amp.gain.exponentialRampToValueAtTime(0.0001, tailStart + tailDur);
    amp.gain.setValueAtTime(0, tailStart + tailDur + 0.002);

    const nz = makeNoiseSource(t, stopAt);
    nz.connect(bp);
    bp.connect(amp);
    amp.connect(preFilterBus);
  }

  function triggerRim(t, vg, p) {
    const tone = pVal(p, 'rim.tone', 0.5);
    const level = pVal(p, 'rim.level', 0.78);

    const outLvl = Math.max(0.001, level * vg * 0.82);
    const baseHz = 360 + tone * 680;

    const tri = ctx.createOscillator();
    tri.type = 'triangle';
    tri.frequency.setValueAtTime(baseHz, t);

    const ping = ctx.createOscillator();
    ping.type = 'sine';
    ping.frequency.setValueAtTime(baseHz * 2.45, t);

    const bp = ctx.createBiquadFilter();
    bp.type = 'bandpass';
    bp.frequency.setValueAtTime(baseHz * 2.1, t);
    bp.Q.setValueAtTime(5.5, t);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, 0.035);
    tri.connect(bp);
    ping.connect(bp);
    bp.connect(amp);
    amp.connect(preFilterBus);
    tri.start(t);
    ping.start(t);
    tri.stop(stopAt);
    ping.stop(stopAt);
  }

  function triggerClaves(t, vg, p) {
    const tone = pVal(p, 'rim.tone', 0.5);
    const level = pVal(p, 'rim.level', 0.78);

    const outLvl = Math.max(0.001, level * vg * 0.72);
    const hz = 2150 + tone * 750;

    const osc = ctx.createOscillator();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(hz, t);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, 0.042);
    osc.connect(amp);
    amp.connect(preFilterBus);
    osc.start(t);
    osc.stop(stopAt);
  }

  function triggerHat(isOpen, t, vg, p) {
    const prefix = isOpen ? 'hat_open' : 'hat_closed';
    const decay = pVal(p, `${prefix}.decay`, 0.5);
    const pitch = pVal(p, `${prefix}.pitch`, 0.5);
    const level = pVal(p, `${prefix}.level`, 0.78);

    if (!isOpen && activeOpenHat) {
      stopVoiceHandle(activeOpenHat, t);
      activeOpenHat = null;
    }
    if (isOpen && activeOpenHat) {
      stopVoiceHandle(activeOpenHat, t);
      activeOpenHat = null;
    }

    const baseHz = 280 + pitch * 340;
    const decSec = isOpen ? (0.16 + decay * 0.92) : (0.025 + decay * 0.14);
    const outLvl = Math.max(0.001, level * vg * (isOpen ? 0.56 : 0.62));

    const sumBus = ctx.createGain();
    sumBus.gain.value = 1;

    const bp = ctx.createBiquadFilter();
    bp.type = 'bandpass';
    bp.frequency.setValueAtTime(7000 + pitch * 4500, t);
    bp.Q.setValueAtTime(1.1, t);

    const hp = ctx.createBiquadFilter();
    hp.type = 'highpass';
    hp.frequency.setValueAtTime(5200 + pitch * 2600, t);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, decSec);

    const oscs = spawnMetallicBank(baseHz, sumBus, t, stopAt + 0.02);
    const nz = makeNoiseSource(t, stopAt + 0.02);
    const nzTrim = ctx.createGain();
    nzTrim.gain.value = 0.48;
    nz.connect(nzTrim);
    nzTrim.connect(sumBus);

    sumBus.connect(bp);
    bp.connect(hp);
    hp.connect(amp);
    amp.connect(preFilterBus);

    if (isOpen) {
      activeOpenHat = {
        gain: amp,
        stopAll(stopTime) {
          oscs.forEach((o) => { try { o.stop(stopTime); } catch (_) {} });
          try { nz.stop(stopTime); } catch (_) {}
        }
      };
    }
  }

  function triggerTomOrConga(isHigh, isConga, t, vg, p) {
    const keyBase = isHigh ? 'tom_hi' : 'tom_lo';
    const pitch = pVal(p, `${keyBase}.pitch`, 0.5);
    const level = pVal(p, `${keyBase}.level`, 0.78);

    const outLvl = Math.max(0.001, level * vg * 0.85);
    let endHz;
    let startHz;
    let sweepSec;
    let decSec;

    if (isConga) {
      endHz = isHigh ? (210 + pitch * 170) : (125 + pitch * 110);
      startHz = endHz * 1.48;
      sweepSec = 0.024;
      decSec = isHigh ? 0.14 : 0.19;
    } else {
      endHz = isHigh ? (120 + pitch * 115) : (68 + pitch * 68);
      startHz = endHz * 2.15;
      sweepSec = 0.055;
      decSec = isHigh ? 0.24 : 0.34;
    }

    const osc = ctx.createOscillator();
    osc.type = isConga ? 'triangle' : 'sine';
    expFreq(osc.frequency, startHz, endHz, t, sweepSec);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, decSec);
    osc.connect(amp);
    amp.connect(preFilterBus);
    osc.start(t);
    osc.stop(stopAt);
  }

  function triggerCymbal(isReverse, t, vg, p) {
    const decay = pVal(p, 'cymbal.decay', 0.5);
    const tone = pVal(p, 'cymbal.tone', 0.5);
    const level = pVal(p, 'cymbal.level', 0.78);

    if (isReverse && activeRevCymbal) {
      stopVoiceHandle(activeRevCymbal, t);
      activeRevCymbal = null;
    }

    const outLvl = Math.max(0.001, level * vg * 0.55);
    const baseHz = 310 + tone * 260;

    const sumBus = ctx.createGain();
    sumBus.gain.value = 1;

    const bp = ctx.createBiquadFilter();
    bp.type = 'bandpass';
    bp.frequency.setValueAtTime(3800 + tone * 5800, t);
    bp.Q.setValueAtTime(0.75, t);

    const hp = ctx.createBiquadFilter();
    hp.type = 'highpass';
    hp.frequency.setValueAtTime(2400 + tone * 3200, t);

    const amp = ctx.createGain();
    let stopAt;

    if (isReverse) {
      const swellDur = 0.18 + decay * 0.85;
      const peakAt = t + swellDur;
      amp.gain.setValueAtTime(0.0005, t);
      amp.gain.exponentialRampToValueAtTime(outLvl, peakAt);
      amp.gain.exponentialRampToValueAtTime(0.0001, peakAt + 0.015);
      amp.gain.setValueAtTime(0, peakAt + 0.018);
      stopAt = peakAt + 0.025;
    } else {
      const decSec = 0.25 + decay * 1.65;
      stopAt = expGain(amp.gain, outLvl, t, decSec);
    }

    const oscs = spawnMetallicBank(baseHz, sumBus, t, stopAt + 0.02);
    const nz = makeNoiseSource(t, stopAt + 0.02);
    const nzTrim = ctx.createGain();
    nzTrim.gain.value = 0.65;
    nz.connect(nzTrim);
    nzTrim.connect(sumBus);

    sumBus.connect(bp);
    bp.connect(hp);
    hp.connect(amp);
    amp.connect(preFilterBus);

    if (isReverse) {
      activeRevCymbal = {
        gain: amp,
        stopAll(stopTime) {
          oscs.forEach((o) => { try { o.stop(stopTime); } catch (_) {} });
          try { nz.stop(stopTime); } catch (_) {}
        }
      };
    }
  }

  function triggerMaracas(t, vg, p) {
    const level = pVal(p, 'maracas_tamb.level', 0.78);
    const outLvl = Math.max(0.001, level * vg * 0.55);

    const hp = ctx.createBiquadFilter();
    hp.type = 'highpass';
    hp.frequency.setValueAtTime(4800, t);

    const amp = ctx.createGain();
    amp.gain.setValueAtTime(0.0005, t);
    amp.gain.linearRampToValueAtTime(outLvl, t + 0.009);
    amp.gain.exponentialRampToValueAtTime(0.0001, t + 0.056);
    amp.gain.setValueAtTime(0, t + 0.058);

    const nz = makeNoiseSource(t, t + 0.065);
    nz.connect(hp);
    hp.connect(amp);
    amp.connect(preFilterBus);
  }

  function triggerTambourine(t, vg, p) {
    const decay = pVal(p, 'tamb.decay', 0.5);
    const level = pVal(p, 'maracas_tamb.level', 0.78);
    const outLvl = Math.max(0.001, level * vg * 0.52);
    const decSec = 0.09 + decay * 0.46;

    const hp = ctx.createBiquadFilter();
    hp.type = 'highpass';
    hp.frequency.setValueAtTime(5200, t);

    const amp = ctx.createGain();
    amp.gain.setValueAtTime(0.0005, t);
    amp.gain.setValueAtTime(outLvl * 0.75, t + 0.001);
    amp.gain.setValueAtTime(outLvl, t + 0.014);
    amp.gain.exponentialRampToValueAtTime(0.0001, t + 0.014 + decSec);
    amp.gain.setValueAtTime(0, t + 0.014 + decSec + 0.002);
    const stopAt = t + 0.014 + decSec + 0.02;

    [4120, 5690, 7430].forEach((hz) => {
      const osc = ctx.createOscillator();
      osc.type = 'square';
      osc.frequency.setValueAtTime(hz, t);
      const jTrim = ctx.createGain();
      jTrim.gain.value = 0.22;
      osc.connect(jTrim);
      jTrim.connect(hp);
      osc.start(t);
      osc.stop(stopAt);
    });

    const nz = makeNoiseSource(t, stopAt);
    const nTrim = ctx.createGain();
    nTrim.gain.value = 0.55;
    nz.connect(nTrim);
    nTrim.connect(hp);

    hp.connect(amp);
    amp.connect(preFilterBus);
  }

  function triggerZap(t, vg, p) {
    const decay = pVal(p, 'zap.decay', 0.5);
    const pitch = pVal(p, 'zap.pitch', 0.5);
    const level = pVal(p, 'zap.level', 0.78);

    const outLvl = Math.max(0.001, level * vg * 0.78);
    const decSec = 0.07 + decay * 0.44;
    const startHz = 650 + pitch * 2600;
    const endHz = 48 + pitch * 90;

    const carrier = ctx.createOscillator();
    carrier.type = 'sine';
    expFreq(carrier.frequency, startHz, endHz, t, decSec * 0.92);

    const mod = ctx.createOscillator();
    mod.type = 'triangle';
    expFreq(mod.frequency, startHz * 1.9, endHz * 1.4, t, decSec * 0.65);

    const modAmt = ctx.createGain();
    expGain(modAmt.gain, 180 + pitch * 420, t, decSec * 0.5);
    mod.connect(modAmt);
    modAmt.connect(carrier.frequency);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, decSec);
    carrier.connect(amp);
    amp.connect(preFilterBus);

    carrier.start(t);
    mod.start(t);
    carrier.stop(stopAt);
    mod.stop(stopAt);
  }

  function triggerVoice(voice, velocity, patch) {
    if (!enabled) return;
    const audioCtx = ensureContext();
    if (!audioCtx) return;
    if (audioCtx.state === 'suspended') {
      audioCtx.resume().catch(() => {});
    }

    const p = patch || lastPatch;
    const t = audioCtx.currentTime + 0.004;
    const vg = velGain(velocity);

    switch (voice) {
      case 'kick1': triggerKick1(t, vg, p); break;
      case 'kick2': triggerKick2(t, vg, p); break;
      case 'snare': triggerSnare(t, vg, p); break;
      case 'clap': triggerClap(t, vg, p); break;
      case 'rim': triggerRim(t, vg, p); break;
      case 'claves': triggerClaves(t, vg, p); break;
      case 'hat_closed': triggerHat(false, t, vg, p); break;
      case 'hat_open': triggerHat(true, t, vg, p); break;
      case 'conga_high': triggerTomOrConga(true, true, t, vg, p); break;
      case 'tom_high': triggerTomOrConga(true, false, t, vg, p); break;
      case 'conga_low': triggerTomOrConga(false, true, t, vg, p); break;
      case 'tom_low': triggerTomOrConga(false, false, t, vg, p); break;
      case 'cymbal': triggerCymbal(false, t, vg, p); break;
      case 'rev_cymbal': triggerCymbal(true, t, vg, p); break;
      case 'maracas': triggerMaracas(t, vg, p); break;
      case 'tambourine': triggerTambourine(t, vg, p); break;
      case 'zap': triggerZap(t, vg, p); break;
      default: break;
    }
  }

  function triggerMetro(isDownbeat, patch) {
    if (!enabled) return;
    const p = patch || lastPatch;
    if (pVal(p, 'metro.on', 0) < 0.5) return;

    const audioCtx = ensureContext();
    if (!audioCtx) return;
    if (audioCtx.state === 'suspended') {
      audioCtx.resume().catch(() => {});
    }

    const vol = pVal(p, 'metro.volume', 0.5);
    const outLvl = Math.max(0.001, vol * (isDownbeat ? 0.55 : 0.36));
    const t = audioCtx.currentTime + 0.004;

    const osc = audioCtx.createOscillator();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(isDownbeat ? 1500 : 1000, t);

    const amp = ctx.createGain();
    const stopAt = expGain(amp.gain, outLvl, t, 0.032);
    osc.connect(amp);
    amp.connect(masterGain); // Post-filter so clicks stay audible even when cutoff is closed
    osc.start(t);
    osc.stop(stopAt);
  }

  async function setEnabled(flag, patch) {
    enabled = Boolean(flag);
    clearTimeout(suspendTimer);
    if (patch) lastPatch = { ...lastPatch, ...patch };

    if (enabled) {
      const audioCtx = ensureContext();
      if (!audioCtx) return false;
      if (audioCtx.state === 'suspended') {
        try { await audioCtx.resume(); } catch (_) {}
      }
      applyPatchSheet(lastPatch);
      return true;
    }

    if (ctx && masterGain) {
      masterGain.gain.setTargetAtTime(0, ctx.currentTime, 0.012);
      suspendTimer = setTimeout(() => {
        if (!enabled && ctx && ctx.state === 'running') {
          ctx.suspend().catch(() => {});
        }
      }, 45);
    }
    return false;
  }

  root.DrumBruteSynth = {
    isEnabled: () => enabled,
    setEnabled,
    applyPatchSheet,
    triggerVoice,
    triggerMetro,
    getContextState: () => (ctx ? ctx.state : 'uninitialized')
  };
})(typeof window !== 'undefined' ? window : globalThis);
