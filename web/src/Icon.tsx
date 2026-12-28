const paths = {
  undo: 'M9 4 3 10l6 6M3 10h11a6 6 0 0 1 0 12h-2',
  route: 'M6 5h10a4 4 0 0 1 0 8H8a3 3 0 0 0 0 6h10M6 5a2 2 0 1 1-4 0 2 2 0 1 1 4 0m16 14a2 2 0 1 1-4 0 2 2 0 1 1 4 0',
  upload: 'M12 16V3m-5 5 5-5 5 5M4 14v5a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5',
  download: 'M12 3v13m-5-5 5 5 5-5M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3',
  chevron: 'm6 9 6 6 6-6',
  sun: 'M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5',
  moon: 'M20.5 14A9 9 0 0 1 10 3.5 9 9 0 1 0 20.5 14Z',
  plus: 'M4 12h16M12 4v16',
  minus: 'M4 12h16',
  fit: 'M3 9V4a1 1 0 0 1 1-1h5m6 0h5a1 1 0 0 1 1 1v5M3 15v5a1 1 0 0 0 1 1h5m6 0h5a1 1 0 0 0 1-1v-5',
  globe: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M2 12h20M12 2c-6 5-6 15 0 20 6-5 6-15 0-20Z',
  settings: 'M3 7h3m5 0h10M3 17h10m5 0h3M11 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0M18 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0',
  close: 'm6 6 12 12M18 6 6 18',
  pin: 'M20 10c0 6-8 12-8 12S4 16 4 10a8 8 0 1 1 16 0ZM15 10a3 3 0 1 1-6 0 3 3 0 1 1 6 0Z',
}

export function Icon({ name }: { name: keyof typeof paths }) {
  return <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d={paths[name]} />
  </svg>
}

export function Logo() {
  return <svg width="34" height="34" viewBox="0 0 34 34" fill="none" aria-hidden="true">
    <rect width="34" height="34" rx="9" fill="var(--accent)" />
    <g stroke="var(--on-accent)" strokeWidth="2.7" strokeLinejoin="round">
      <path d="M8 23V12l9 9 9-9v11" />
      <circle cx="8" cy="24" r="2.2" fill="var(--accent)" />
      <circle cx="26" cy="24" r="2.2" fill="var(--accent)" />
    </g>
  </svg>
}
