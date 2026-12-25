// One YouTube search at a time, shared by the add window and Spotlight. Runs
// only when asked (`run`), never per keystroke: a search costs 100 of the key's
// 10,000 daily units. Results are kept for the session so going back to the
// same words costs nothing.
import React from 'react';
import { searchYouTube, ytErrorText, type YtResult } from './ytApi';
import { useYtKey } from './useYtKey';

const cache = new Map<string, YtResult[]>();

export interface YtSearch {
  hasKey: boolean;
  query: string;
  results: YtResult[];
  loading: boolean;
  error: string | null;
  run: (q: string) => void;
  clear: () => void;
}

export function useYouTubeSearch(): YtSearch {
  const [key] = useYtKey();
  const [query, setQuery] = React.useState('');
  const [results, setResults] = React.useState<YtResult[]>([]);
  const [loading, setLoading] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const seq = React.useRef(0);

  const run = React.useCallback(
    (raw: string) => {
      const q = raw.trim();
      if (!q || !key) return;
      setQuery(q);
      setError(null);
      const hit = cache.get(q.toLowerCase());
      if (hit) {
        setResults(hit);
        setLoading(false);
        return;
      }
      const mine = ++seq.current;
      setLoading(true);
      searchYouTube(q, key)
        .then((r) => {
          cache.set(q.toLowerCase(), r);
          if (mine === seq.current) setResults(r);
        })
        .catch((e) => {
          if (mine === seq.current) {
            setResults([]);
            setError(ytErrorText(e));
          }
        })
        .finally(() => {
          if (mine === seq.current) setLoading(false);
        });
    },
    [key]
  );

  const clear = React.useCallback(() => {
    seq.current++;
    setQuery('');
    setResults([]);
    setLoading(false);
    setError(null);
  }, []);

  return { hasKey: !!key, query, results, loading, error, run, clear };
}
