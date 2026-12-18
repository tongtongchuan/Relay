const strokes = {
  settings: 'M4 7h16M4 17h16M9 4v6M15 14v6',
  image: 'M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM3 16l5-5 5 5 3-3 5 5M15 8a1 1 0 1 1 2 0 1 1 0 1 1-2 0',
  shield: 'M12 3 4 6v5q0 6 8 10 8-4 8-10V6ZM9 12l2 2 4-5',
  copy: 'M8 10q0-2 2-2h9q2 0 2 2v9q0 2-2 2h-9q-2 0-2-2ZM16 5q0-2-2-2H5Q3 3 3 5v9q0 2 2 2',
  check: 'm4 12 6 6L20 6',
  bottom: 'M12 4v16m-7-7 7 7 7-7',
  external: 'M14 4h6v6m0-6L10 14M10 5H6q-2 0-2 2v11q0 2 2 2h11q2 0 2-2v-4',
  panel: 'M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Zm4 0v16',
  compose: 'M12 4H6a3 3 0 0 0-3 3v11a3 3 0 0 0 3 3h11a3 3 0 0 0 3-3v-6M17 4l3 3m.5-3.5a2.1 2.1 0 0 1 0 3L12 15l-4 1 1-4 8.5-8.5a2.1 2.1 0 0 1 3 0Z',
  folder: 'M3 7V6a2 2 0 0 1 2-2h5l2.5 3H19a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2ZM3 9h18',
  stop: 'M6 6h12v12H6Z',
  plus: 'M5 12h14M12 5v14',
  down: 'm6 9 6 6 6-6',
  right: 'm9 6 6 6-6 6',
  back: 'M20 12H4m7-7-7 7 7 7',
  up: 'M12 20V4m-7 7 7-7 7 7',
  refresh: 'M20 11a8 8 0 1 0-2 6M20 5v6h-6',
  close: 'm6 6 12 12M6 18 18 6',
  sliders: 'M3 7h4m5 0h9M3 17h10m5 0h3M12 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Zm6 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Z',
  layers: 'm12 3 10 5-10 5L2 8Zm-10 9 10 5 10-5M2 16l10 5 10-5',
}

export function Icon({ name, size = 18 }: { name: keyof typeof strokes; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" stroke="currentColor" fill="none"
      strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={strokes[name]} />
    </svg>
  )
}
