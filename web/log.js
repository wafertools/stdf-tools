// What the program did and how it went, kept in memory for a bug report: a dismissed message is otherwise gone, and
// the desktop app has no console. Findings about a file are in its report, not here.
//
// Nothing that names a file is kept, since lot and product names can be confidential.

const KEEP = 200;
const entries = [];
const names = new Set();

// Note a name or path to be left out of anything recorded.
export function hide(...them) {
  for (const n of them) if (n) names.add(n);
}

export function scrub(text) {
  let t = String(text);
  // Longest first, so that a path goes before the name at its end.
  for (const n of [...names].sort((a, b) => b.length - a.length)) t = t.split(n).join('<file>');
  return t
    // Where in the program a failure happened is kept, without the folders of the machine that built it.
    .replace(/(?:[A-Za-z]:)?(?:[\\/][^\\/:\n]+)*[\\/]([\w.-]+\.rs:\d+)/g, '$1')
    .replace(/(?:[A-Za-z]:\\|\/(?:home|Users|media|mnt|tmp|var|run)\/)[^\n:'"]*/g, '<path>')
    .replace(/[^\s'"<>:\\/]+\.(?:stdf|std|atdf|atd|zip|gz|bz2|csv)\b/gi, '<file>')
    .slice(0, 300);
}

export function record({ what, file, bytes, seconds, error }) {
  entries.push({ at: new Date(), what, file, bytes, seconds, error: error && scrub(error) });
  if (entries.length > KEEP) entries.shift();
}

const two = (n) => String(n).padStart(2, '0');

export function report(about) {
  const lines = entries.map((e) => [
    `${two(e.at.getHours())}:${two(e.at.getMinutes())}:${two(e.at.getSeconds())}`,
    e.what,
    e.file ? `file ${e.file}` : '',
    e.bytes ? `${(e.bytes / 1048576).toFixed(1)} MB` : '',
    e.seconds != null ? `${e.seconds.toFixed(2)} s` : '',
    e.error ? `ERROR ${e.error}` : '',
  ].filter(Boolean).join('  '));
  return [...about, '', ...(lines.length ? lines : ['Nothing has been done yet.'])].join('\n');
}
