/**
 * A default name for a key that nobody named.
 *
 * Two keys with the same name cannot be told apart in the list, and
 * that list is where somebody decides which one to revoke.  A name
 * that carries the moment it was made does that job without asking
 * anybody to type anything -- and it sorts, so the oldest is on top.
 *
 * The prefix says what the thing is, not who it is for: a key handed
 * to a scheduled job is not an "agent" key, and calling it one puts
 * a wrong fact on the label.  "apikey" is dull, but it is right.
 *
 * The time is the browser's, not the server's: the person who reads
 * the name later is the one whose clock is on the wall.
 */
export function defaultTokenName(now: Date = new Date()): string {
  const p = (n: number) => String(n).padStart(2, '0');
  const date = `${now.getFullYear()}${p(now.getMonth() + 1)}${p(now.getDate())}`;
  const time = `${p(now.getHours())}${p(now.getMinutes())}`;
  return `apikey-${date}-${time}`;
}
