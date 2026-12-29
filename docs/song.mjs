// Same eight four-second phrases as practice.py, after one bar pair of intro.
export const lines = [
  '窗外的灯火亮起来',
  '跟着晚风轻轻摇摆',
  '等你开口唱第一拍',
  '让整个房间醒过来',
  'Meet me in the city lights',
  'Keep the beat and hold it tight',
  'All our voices fill the sky',
  'Sing beneath the city lights',
];

export function cueAt(seconds) {
  const t = Number.isFinite(seconds) ? Math.min(36, Math.max(0, seconds)) : 0;
  const index = Math.min(lines.length - 1, Math.floor(t / 4) - 1);
  const visible = Math.max(index, 0);
  return {
    index,
    current: lines[visible],
    next: lines[visible + 1] || '',
    fraction: index < 0 ? 0 : t / 4 - index - 1,
  };
}
