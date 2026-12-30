// Fills in artist PHOTOS in the background, so the ARTISTS grid shows faces
// before you ever open an artist. Without it, a photo only appeared once you
// opened that artist's page (or pressed the full prefetch in Settings).
//
// Deezer only, on purpose: it is one fast request per artist (~120ms spacing),
// so a 150-artist library is done in well under a minute. Bios come from
// MusicBrainz, which allows ~1 request/second and sheds load with 503s, so they
// are NOT fetched here. Each row is saved `incomplete`, and the artist page (or
// the full prefetch) finishes the bio when it is actually wanted.
//
// Gated on the same opt-in as every other artist lookup (FETCH_ARTIST_PHOTOS),
// and it only asks about artists with no cached row, so after the first pass
// it costs nothing until new artists are imported.
import { useEffect, useMemo, useRef } from 'react';
import type { ArtistProfile } from '../types';
import { resolveArtistImage } from '../services/artistImage';
import { PROFILE_VERSION } from '../services/artistProfile';
import { getAllArtistProfiles, saveArtistProfile } from '../services/dbService';
import { collectArtists, normalizeArtist } from '../utils/artistCredits';

/** Wait after launch / an import before starting, so it never competes with startup. */
const START_DELAY_MS = 4000;

export function useArtistPhotoAutofill(tracks: { artist?: string }[], enabled: boolean): void {
  const running = useRef(false);
  // Artists this session already asked about (hit or miss), so a library change
  // doesn't re-ask the same names.
  const asked = useRef(new Set<string>());

  // Re-run only when the set of artists changes, not on every track edit.
  const signature = useMemo(
    () => (enabled ? collectArtists(tracks).join('\u0001') : ''),
    [tracks, enabled]
  );

  useEffect(() => {
    if (!enabled || !signature) return;
    const api = (window as any).electronAPI;
    if (!api?.httpGetJson) return; // browser preview: no backend to fetch through
    const get = (url: string) => api.httpGetJson(url);

    let cancelled = false;
    const timer = window.setTimeout(async () => {
      if (running.current) return;
      running.current = true;
      try {
        const cached = await getAllArtistProfiles();
        const known = new Set<string>();
        for (const p of cached) {
          if ((p.v ?? 1) < PROFILE_VERSION) continue; // old rows predate photos
          known.add(p.key);
          known.add(normalizeArtist(p.name || p.key));
        }

        for (const name of signature.split('\u0001')) {
          if (cancelled) break;
          const key = name.trim().toLowerCase();
          const norm = normalizeArtist(name);
          if (known.has(key) || known.has(norm) || asked.current.has(norm)) continue;
          asked.current.add(norm);

          try {
            const image = await resolveArtistImage(name, get);
            const row: ArtistProfile = {
              key,
              name,
              sources: image?.link ? [{ label: 'Deezer', url: image.link }] : [],
              fetchedAt: Date.now(),
              v: PROFILE_VERSION,
              imageUrl: image?.imageUrl,
              thumbUrl: image?.thumbUrl,
              incomplete: true,
            };
            await saveArtistProfile(row);
          } catch {
            // Offline / Deezer hiccup: forget we asked, so a later run retries.
            asked.current.delete(norm);
          }
        }
      } catch {
        /* cache unreadable — try again on the next library change */
      } finally {
        running.current = false;
      }
    }, START_DELAY_MS);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [enabled, signature]);
}
