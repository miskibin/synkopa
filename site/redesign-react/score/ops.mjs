// The march as project ops, for `synkopa -p march.synkopa apply --file ops.json`.
import { BARS, notes } from './march.mjs'
const ch = 9001
console.log(JSON.stringify([
  { op: 'putChannel', channel: { id: ch, name: 'Grand Piano', kind: 'keys', color: '#e0a44a', vol: 0.7937, pan: 0, mute: false, solo: false, insert: 1, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 60 } },
  { op: 'putPattern', pattern: { id: 9002, name: 'Wedding March', color: '#7c8cf8', bar: 4, len: BARS * 4, minLen: BARS * 4, notes: notes.map(({ p, step, len, v }) => ({ ch, step, len, p, v, trig: false })) } },
]))
